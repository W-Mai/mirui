//! Analysis of `#[compose]` functions and `ui!(compose ..)` slot declarations
//! for the typed pipeline.

use std::collections::{BTreeMap, BTreeSet};

use syn::ItemFn;

use super::system::{Described, Handler, Locals};
use crate::compose::{ComposeParamKind, parse_role_type};
use crate::niche::NicheDeclIr;
use crate::resolve::{Binding, Class, Kind, WidgetPlan};
use crate::ui::{EventHandlerIr, NicheNodeIr, UiNodeIr, UiWidgetKind, WidgetNodeIr};
use mirui_schema::style::{StyleFieldId, StyleTarget};

/// A widget as typed `ui!` code sees it.
#[derive(Clone, Debug, Default)]
pub struct WidgetShape {
    /// The widget's own props and the common props of its namespace.
    pub props: BTreeSet<String>,
}

/// The `ui!(compose Name ..)` declarations of the crate, by name, each with
/// what its module declares, and the names an `#[install]` registers with
/// `with_widget(ui!(compose Name))`.
#[derive(Default)]
pub struct Niches {
    pub decls: BTreeMap<String, Vec<(NicheDeclIr, Locals)>>,
    pub installed: BTreeSet<String>,
}

/// A value compose arguments or niche parameters forward: a named type, a
/// tuple or array of them, or a borrowed string.
fn forwarded(ty: &syn::Type) -> bool {
    match ty {
        syn::Type::Path(p) => p.qself.is_none(),
        syn::Type::Tuple(t) => t.elems.iter().all(forwarded),
        syn::Type::Array(a) => forwarded(&a.elem),
        syn::Type::Paren(p) => forwarded(&p.elem),
        syn::Type::Reference(r) => {
            r.mutability.is_none()
                && matches!(r.elem.as_ref(), syn::Type::Path(p) if p.path.is_ident("str"))
        }
        _ => false,
    }
}

/// Whether `f` is a `#[compose]` typed code compiles (see the module docs).
pub fn typed(f: &ItemFn, locals: &Locals, described: &Described, niches: &Niches) -> bool {
    let model = |ty: &syn::Type| {
        if let Some(item) = crate::model::parse_model_list_item_type(ty) {
            return matches!(&item, syn::Type::Path(p) if p.qself.is_none()
                && p.path.segments.len() == 1
                && locals.is_model(&p.path.segments[0].ident.to_string()));
        }
        if let Some((_, item)) = crate::model::parse_model_map_type(ty) {
            return matches!(&item, syn::Type::Path(p) if p.qself.is_none()
                && p.path.segments.len() == 1
                && locals.is_model(&p.path.segments[0].ident.to_string()));
        }
        if crate::model::parse_model_set_key_type(ty).is_some() {
            return true;
        }
        matches!(ty, syn::Type::Path(p) if p.qself.is_none()
            && ((p.path.segments.len() == 1
                && locals.is_model(&p.path.segments[0].ident.to_string()))
                || p.path
                    .segments
                    .last()
                    .is_some_and(|s| described.models.contains(&s.ident.to_string()))))
    };
    let entity = |ty: &syn::Type| matches!(ty, syn::Type::Path(p) if p.qself.is_none() && p.path.is_ident("Entity"));
    (super::has_attr(&f.attrs, "compose") || super::has_attr(&f.attrs, "preview"))
        && super::ROLE_ATTRS
            .iter()
            .filter(|r| **r != "compose" && **r != "preview")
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
                    Ok(ComposeParamKind::ModelRead(ty)) => model(&ty),
                    Ok(ComposeParamKind::Plain(ty) | ComposeParamKind::Prop(ty)) => forwarded(&ty),
                    _ => false,
                }
        })
        && ui_body(&f.block).is_some_and(|parts| {
            let cx = Cx::new(f, locals, described, niches);
            crate::ui::parse_ui_parts(&parts)
                .is_ok_and(|tree| tree.root.is_none() && cx.nodes(&tree.nodes))
        })
}

/// What the tree of one compose may refer to.
struct Cx<'a> {
    locals: &'a Locals,
    described: &'a Described,
    widgets: &'a BTreeMap<String, WidgetShape>,
    handlers: &'a BTreeMap<String, Handler>,
    bindable: &'a BTreeSet<String>,
    /// The components the API catalog describes.
    components: &'a BTreeSet<String>,
    /// Its `model!` parameters and the model each names.
    models: BTreeMap<String, String>,
    /// Inside the pages a page widget builds.
    in_page: std::cell::Cell<bool>,
    niches: &'a Niches,
    /// The declarations being expanded, outermost first.
    expanding: Vec<String>,
    /// In a declaration's template, the slots it declares so far.
    slots: Option<std::cell::RefCell<BTreeSet<String>>>,
    /// Inside an `if` or `match` arm.
    in_arm: std::cell::Cell<u32>,
}

/// The tokens of a `ui!` macro call (including path-qualified `mirui::ui!` /
/// `crate::ui!`).
fn ui_macro_tokens(mac: &syn::Macro) -> Option<proc_macro2::TokenStream> {
    mac.path
        .segments
        .last()
        .is_some_and(|s| s.ident == "ui")
        .then(|| mac.tokens.clone())
}

/// Extract a `ui!` token stream from a block's tail expression: either a
/// direct `ui! { ... }`, a nested single-statement block, or an `if` / `match`
/// whose branches each evaluate to a `ui!` tree.
fn ui_tail_tokens(expr: &syn::Expr) -> Option<proc_macro2::TokenStream> {
    match expr {
        syn::Expr::Macro(m) => ui_macro_tokens(&m.mac),
        syn::Expr::Block(b) if b.label.is_none() && b.block.stmts.len() == 1 => {
            match &b.block.stmts[0] {
                syn::Stmt::Macro(m) => ui_macro_tokens(&m.mac),
                syn::Stmt::Expr(e, _) => ui_tail_tokens(e),
                _ => None,
            }
        }
        syn::Expr::If(i) if !matches!(i.cond.as_ref(), syn::Expr::Let(_)) => {
            let cond = &i.cond;
            let then_tokens = ui_branch_tokens(&i.then_branch)?;
            let else_part = match &i.else_branch {
                Some((_, else_expr)) => {
                    let et = ui_tail_tokens(else_expr)?;
                    quote::quote!(else { #et })
                }
                None => quote::quote!(),
            };
            Some(quote::quote!(if #cond { #then_tokens } #else_part))
        }
        syn::Expr::Match(m) => {
            let scrut = &m.expr;
            let mut arms = Vec::with_capacity(m.arms.len());
            for arm in &m.arms {
                let pat = &arm.pat;
                let guard = arm.guard.as_ref().map(|(_, g)| quote::quote!(if #g));
                let body = ui_tail_tokens(&arm.body)?;
                arms.push(quote::quote!(#pat #guard => { #body }));
            }
            Some(quote::quote!(match #scrut { #(#arms)* }))
        }
        _ => None,
    }
}

fn ui_stmt_tokens(stmt: &syn::Stmt) -> Option<proc_macro2::TokenStream> {
    match stmt {
        syn::Stmt::Macro(m) => ui_macro_tokens(&m.mac),
        syn::Stmt::Expr(e, _) => ui_tail_tokens(e),
        syn::Stmt::Local(l)
            if matches!(l.pat, syn::Pat::Wild(_))
                && l.init.as_ref().is_some_and(|i| i.diverge.is_none()) =>
        {
            ui_tail_tokens(&l.init.as_ref()?.expr)
        }
        _ => None,
    }
}

fn ui_branch_tokens(block: &syn::Block) -> Option<proc_macro2::TokenStream> {
    if block.stmts.is_empty() {
        return None;
    }
    let mut combined = proc_macro2::TokenStream::new();
    for stmt in &block.stmts {
        combined.extend(ui_stmt_tokens(stmt)?);
    }
    Some(combined)
}

/// Split a compose block into `(prelude_len, ui_parts)`: leading `let`
/// bindings (with an initializer and no `else`) and local items, followed by
/// one or more `ui!` statements (directly, via `if`/`match`, `let _ = ui!`,
/// or `let e = ui! { .. }; e`).
pub fn ui_body_split(block: &syn::Block) -> Option<(usize, Vec<proc_macro2::TokenStream>)> {
    let stmts = &block.stmts;
    if stmts.is_empty() {
        return None;
    }
    // `...; let e = ui! { ... }; e`
    if stmts.len() >= 2
        && let syn::Stmt::Expr(syn::Expr::Path(p), None) = &stmts[stmts.len() - 1]
        && let Some(ret_ident) = p.path.get_ident()
        && let syn::Stmt::Local(l) = &stmts[stmts.len() - 2]
        && let syn::Pat::Ident(pi) = &l.pat
        && pi.subpat.is_none()
        && pi.ident == *ret_ident
        && let Some(init) = l.init.as_ref().filter(|i| i.diverge.is_none())
        && let Some(tokens) = ui_tail_tokens(&init.expr)
    {
        let start = stmts.len() - 2;
        let prelude_ok = stmts[..start].iter().all(|s| match s {
            syn::Stmt::Local(l) => l.init.as_ref().is_some_and(|i| i.diverge.is_none()),
            syn::Stmt::Item(_) => true,
            _ => false,
        });
        if prelude_ok {
            return Some((start, vec![tokens]));
        }
    }
    // Trailing run of 1+ `ui!` statements after `let` / item prelude.
    let mut ui_start = stmts.len();
    let mut parts: Vec<proc_macro2::TokenStream> = Vec::new();
    while ui_start > 0 {
        if let Some(tokens) = ui_stmt_tokens(&stmts[ui_start - 1]) {
            parts.push(tokens);
            ui_start -= 1;
        } else {
            break;
        }
    }
    if parts.is_empty() {
        return None;
    }
    if !stmts[..ui_start].iter().all(|s| match s {
        syn::Stmt::Local(l) => l.init.as_ref().is_some_and(|i| i.diverge.is_none()),
        syn::Stmt::Item(_) => true,
        _ => false,
    }) {
        return None;
    }
    parts.reverse();
    Some((ui_start, parts))
}

/// The token streams of the `ui!` statements the block ends in (directly or
/// via `if`/`match`), after prelude `let` bindings (with an initializer and no
/// `else`) and local items (`const`/`use`/`fn`/types), which run once when the
/// compose is mounted.
pub fn ui_body(block: &syn::Block) -> Option<Vec<proc_macro2::TokenStream>> {
    ui_body_split(block).map(|(_, parts)| parts)
}

impl<'a> Cx<'a> {
    fn new(f: &ItemFn, locals: &'a Locals, described: &'a Described, niches: &'a Niches) -> Self {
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
                models.insert(name, model.ident.to_string());
            }
        }
        Cx {
            locals,
            described,
            widgets: &described.widgets,
            handlers: &locals.handlers,
            bindable: &described.bindable_events,
            components: &described.components,
            models,
            in_page: std::cell::Cell::new(false),
            niches,
            expanding: Vec::new(),
            slots: None,
            in_arm: std::cell::Cell::new(0),
        }
    }

    /// Whether `[..]` entry `e` makes a component of the module or one the
    /// API catalog describes: a constructor call, struct literal or unit
    /// path naming one, a call of one of its associated functions or of a
    /// function of the module, without an `id(..)` lookup the native expansion rewrites.
    fn component(&self, e: &syn::Expr) -> bool {
        // A builder chain (`DropShadow::new(..).with_opacity(..)`) makes
        // what its first call makes, which typed code checks.
        let mut e = e;
        while let syn::Expr::MethodCall(m) = e {
            e = &m.receiver;
        }
        let path = match e {
            syn::Expr::Call(c) => match c.func.as_ref() {
                syn::Expr::Path(p) if p.qself.is_none() => &p.path,
                _ => return false,
            },
            syn::Expr::Struct(s) if s.qself.is_none() => &s.path,
            syn::Expr::Path(p) if p.qself.is_none() => &p.path,
            _ => return false,
        };
        let names = |name: &syn::PathSegment| {
            let name = name.ident.to_string();
            self.locals.is_component(&name) || self.components.contains(&name)
        };
        // A function of the module making one, whose result typed code
        // checks.
        let helper = matches!(e, syn::Expr::Call(_))
            && path
                .get_ident()
                .is_some_and(|i| i.to_string().starts_with(|c: char| c.is_ascii_lowercase()));
        let mut segments = path.segments.iter().rev();
        helper
            || segments.next().is_some_and(names)
            || matches!(e, syn::Expr::Call(_) | syn::Expr::Path(_))
                && segments.next().is_some_and(names)
    }

    /// An instance of declaration `w.name` (see [`niche_declaration`]):
    /// registered, not inside its own expansion, its arguments the
    /// declaration's parameters (a `$` one for a `prop!` parameter), its
    /// other attributes those of a `View`, and its children `@slot` fills
    /// of declared slots and nodes appended after the template, which the
    /// declaration's module expands as typed code.
    fn niche(&self, w: &WidgetNodeIr) -> bool {
        let name = w.name.to_string();
        let Some([(decl, locals)]) = self.niches.decls.get(&name).map(Vec::as_slice) else {
            return false;
        };
        let Some(view_shape) = self.widgets.get("View") else {
            return false;
        };
        if !self.niches.installed.contains(&name)
            || self.expanding.contains(&name)
            || !w.events.iter().all(|e| self.event(e, "View"))
            || !w.enchants.iter().all(|e| self.component(e))
            || !decl.params.iter().all(|p| forwarded(&p.ty))
        {
            return false;
        }
        let param = |n: &str| decl.params.iter().find(|p| p.name == n);
        let arguments = w.resolve().authored().all(|(a, _)| match param(&a.name) {
            Some(p) => match a.binding {
                Binding::Reactive => p.prop,
                Binding::Static => plain_argument(a.value),
                _ => false,
            },
            None => true,
        });
        let mut view = w.clone();
        view.name = syn::Ident::new("View", w.name.span());
        view.widget_id = Some(mirui_schema::widget::WidgetId::View);
        view.kind = UiWidgetKind::Layout;
        view.children = Vec::new();
        view.remove_attrs(|n| param(n).is_some());
        let mut declared = BTreeSet::new();
        declared_slots(&decl.nodes, &mut declared);
        let children = w.children.iter().all(|child| match child {
            UiNodeIr::Niche(fill) if !fill.is_declaration => {
                declared.contains(&fill.name.to_string()) && self.nodes(&fill.body)
            }
            other => self.nodes(std::slice::from_ref(other)),
        });
        if !(arguments && lowered(&view, &view.resolve(), view_shape) && children) {
            return false;
        }
        let mut expanding = self.expanding.clone();
        expanding.push(name);
        let template = Cx {
            locals,
            described: self.described,
            widgets: self.widgets,
            handlers: &locals.handlers,
            bindable: self.bindable,
            components: self.components,
            models: BTreeMap::new(),
            in_page: std::cell::Cell::new(self.in_page.get()),
            niches: self.niches,
            expanding,
            slots: Some(Default::default()),
            in_arm: std::cell::Cell::new(0),
        };
        template.nodes(&decl.nodes)
    }

    /// `@@name { default }` in a template: declared once, not under an
    /// `if` or `match`, which would place it more than once.
    fn slot(&self, slot: &NicheNodeIr) -> bool {
        slot.is_declaration
            && self.in_arm.get() == 0
            && self
                .slots
                .as_ref()
                .is_some_and(|s| s.borrow_mut().insert(slot.name.to_string()))
            && self.nodes(&slot.body)
    }

    fn callee(&self, name: &str) -> bool {
        thread_local! {
            static CHECKING: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        let Some((f, def_locals)) = self.locals.composes.get(name) else {
            return false;
        };
        if CHECKING.with(|c| c.borrow().iter().any(|n| n == name)) {
            return false;
        }
        CHECKING.with(|c| c.borrow_mut().push(name.to_string()));
        let ok = typed(
            f,
            def_locals.as_deref().unwrap_or(self.locals),
            self.described,
            self.niches,
        );
        CHECKING.with(|c| c.borrow_mut().pop());
        ok
    }

    fn arm(&self, body: &[UiNodeIr]) -> bool {
        self.in_arm.set(self.in_arm.get() + 1);
        let ok = self.nodes(body);
        self.in_arm.set(self.in_arm.get() - 1);
        ok
    }

    fn nodes(&self, nodes: &[UiNodeIr]) -> bool {
        nodes.iter().all(|node| match node {
            UiNodeIr::Widget(w) => {
                let Some(shape) = self.widgets.get(&w.name.to_string()) else {
                    return self.niche(w);
                };
                let name = w.name.to_string();
                let page = page_widget(&name);
                let cell = cell_widget(&name);
                (w.kind == UiWidgetKind::Layout
                    || text_widget(&name)
                    || page
                    || component_widget(w)
                    || described_widget(w))
                    && w.events.iter().all(|e| match create_page(e) {
                        Some(c) => page && !self.in_page.get() && self.pages(c),
                        None => match create_cell(e) {
                            Some(c) => cell && !self.in_page.get() && self.cells(c),
                            None => self.event(e, &name),
                        },
                    })
                    && (!page || page_route(w).is_some())
                    && w.enchants.iter().all(|e| self.component(e))
                    && lowered(w, &w.resolve(), shape)
                    && self.nodes(&w.children)
            }
            // `$` control flow directly inside a `$` arm is the front end's
            // error, as native.
            UiNodeIr::If(i) => i.branches.iter().all(|b| self.arm(&b.body)),
            // As `if`. An arm whose pattern binds builds with the values it
            // introduces; an inline handler under it keeps them as captures.
            UiNodeIr::Match(m) => m.arms.iter().all(|a| self.arm(&a.body)),
            UiNodeIr::Niche(slot) => self.slot(slot),
            // A row is built once per item, as an arm is built once.
            UiNodeIr::Walk(w) => self.arm(&w.body),
            // A compose of the module typed code compiles.
            UiNodeIr::Compose(c) => c.children.is_empty() && self.callee(&c.function.to_string()),
            _ => false,
        })
    }

    /// `on E(handler::callback(args))` or an inline closure: a described
    /// event whose binding callable installs the handler, or an event of
    /// the module, and a typed handler of that event given each
    /// installation argument, a model as the compose's own parameter.
    fn event(&self, e: &EventHandlerIr, widget: &str) -> bool {
        // `on Ping::EVENT`: an `#[event]` struct of the module, which takes
        // no options. A bare `on E` may name the event of the widget it is
        // written on (`on ValueChanged` on a `ProgressBar`).
        let own = format!("{widget}{}", e.name);
        let name = match &e.qualifier {
            None if self.bindable.contains(&e.name.to_string()) => e.name.to_string(),
            None if self.bindable.contains(&own) => e.name.to_string(),
            Some(q)
                if e.name == "EVENT"
                    && e.options.is_empty()
                    && (self.locals.is_event(&q.to_string())
                        || self.bindable.contains(&q.to_string())) =>
            {
                q.to_string()
            }
            // `on TextEditing::Changed`: a described event of the owner.
            Some(q) if self.bindable.contains(&format!("{q}{}", e.name)) => e.name.to_string(),
            _ => return false,
        };
        if let Some(c) = inline_closure(&e.callback) {
            return self.inline(c, &name);
        }
        let syn::Expr::Call(call) = &e.callback else {
            return false;
        };
        let syn::Expr::Path(func) = call.func.as_ref() else {
            return false;
        };
        let segs: Vec<_> = func.path.segments.iter().collect();
        let [.., handler, callback] = segs.as_slice() else {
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
                    Some(model) => {
                        self.locals.is_model(model)
                            || model_arg(arg).and_then(|m| self.models.get(&m)) == Some(model)
                    }
                    None => true,
                })
    }
}

impl Cx<'_> {
    /// `on CreatePage(|ev| ui!(..))`: a closure of at most one parameter
    /// whose body is optional `let` statements and one `ui!` tree typed code
    /// builds, reading the parameter only as `ev.route()`.
    fn pages(&self, c: &syn::ExprClosure) -> bool {
        let Some((param, lets, parts)) = page_closure(c) else {
            return false;
        };
        let Ok(tree) = crate::ui::parse_ui_parts(&parts) else {
            return false;
        };
        if let Some((param, _)) = &param
            && (!lets
                .iter()
                .all(|s| reads_only_route(&quote::quote!(#s), param))
                || !parts.iter().all(|tokens| reads_only_route(tokens, param)))
        {
            return false;
        }
        self.in_page.set(true);
        let built = self.nodes(&tree.nodes);
        self.in_page.set(false);
        built
    }

    /// `on CreateCell(|ev| ui!(..))`: a closure of at most one parameter
    /// whose body is optional `let` statements and one `ui!` tree typed code
    /// builds.
    fn cells(&self, c: &syn::ExprClosure) -> bool {
        let Some((_, _, parts)) = cell_closure(c) else {
            return false;
        };
        let Ok(tree) = crate::ui::parse_ui_parts(&parts) else {
            return false;
        };
        self.in_page.set(true);
        let built = self.nodes(&tree.nodes);
        self.in_page.set(false);
        built
    }

    /// An inline event closure, `on E { .. }`, `on E(|event| ..)` or a role
    /// closure `on E(|theme: res!(Theme), cmds: commands!()| ..)`: either one
    /// plain parameter borrowing the payload, or explicit role parameters
    /// (`res!`, `query!`, `commands!`, `event!`, `entity!`), with a body of
    /// typed code that mounts nothing and leaves the native callback's context
    /// alone. The compose's parameters and the bindings of the arms around are
    /// kept for it.
    fn inline(&self, c: &syn::ExprClosure, event_name: &str) -> bool {
        if c.asyncness.is_some()
            || c.constness.is_some()
            || c.movability.is_some()
            || c.lifetimes.is_some()
            || !matches!(c.output, syn::ReturnType::Default)
        {
            return false;
        }
        let inputs: Vec<&syn::Pat> = c.inputs.iter().collect();
        let role_closure = inputs.iter().any(|p| matches!(p, syn::Pat::Type(_)));
        let inputs_ok = if !role_closure {
            match inputs.as_slice() {
                [syn::Pat::Ident(pi)] => pi.by_ref.is_none() && pi.subpat.is_none(),
                [syn::Pat::Wild(_)] => true,
                _ => false,
            }
        } else {
            let last = |ty: &syn::Type, set: &BTreeSet<String>| {
                matches!(ty, syn::Type::Path(p)
                    if p.path.segments.last().is_some_and(|s| set.contains(&s.ident.to_string())))
            };
            let local_comp = |ty: &syn::Type| {
                matches!(ty, syn::Type::Path(p) if p.qself.is_none()
                    && p.path.segments.len() == 1
                    && self.locals.is_component(&p.path.segments[0].ident.to_string()))
            };
            let local_event = |ty: &syn::Type| {
                matches!(ty, syn::Type::Path(p) if p.qself.is_none()
                    && p.path.segments.len() == 1
                    && self.locals.is_event(&p.path.segments[0].ident.to_string()))
            };
            let queried = |ty: &syn::Type| local_comp(ty) || last(ty, &self.described.components);
            let body_block: syn::Block = match c.body.as_ref() {
                syn::Expr::Block(b) => b.block.clone(),
                expr => syn::parse_quote!({ #expr }),
            };
            !inputs.is_empty()
                && inputs.iter().all(|input| {
                    let syn::Pat::Type(pt) = input else {
                        return false;
                    };
                    match parse_role_type(&pt.ty) {
                        Ok(
                            ComposeParamKind::ResourceRead(ty)
                            | ComposeParamKind::ResourceMut(ty)
                            | ComposeParamKind::ResourceOptional(ty),
                        ) => last(&ty, &self.described.resources),
                        Ok(ComposeParamKind::Query(q)) => {
                            q.items.iter().all(|item| match item {
                                crate::compose::QueryItemIr::Entity(_) => true,
                                crate::compose::QueryItemIr::Component { ty, .. } => queried(ty),
                            }) && q.filters.iter().all(|f| queried(&f.ty))
                        }
                        Ok(ComposeParamKind::Commands) => match pt.pat.as_ref() {
                            syn::Pat::Ident(id) => super::system::staged_commands(
                                &body_block,
                                &id.ident,
                                &queried,
                                &local_event,
                                &self.described.commands,
                            ),
                            _ => false,
                        },
                        Ok(ComposeParamKind::Entity) => true,
                        Ok(ComposeParamKind::Event(ty)) => {
                            let matches_bound = matches!(&ty, syn::Type::Path(p)
                                if p.path.segments.last().is_some_and(|s| s.ident == event_name));
                            matches_bound || local_event(&ty) || last(&ty, &self.described.events)
                        }
                        _ => false,
                    }
                })
        };
        if !inputs_ok {
            return false;
        }
        let mut body = InlineBody {
            locals: self.locals,
            described: self.described,
            foreign: false,
        };
        syn::visit::Visit::visit_expr(&mut body, &c.body);
        !body.foreign
    }
}

/// What an inline event body uses that typed code does not lower: the
/// native callback's `cx`, `ui!`, resource role macros (`res!`,
/// `resources!`), and `commands!()` calls other than staged ECS commands
/// (`insert`, `remove`, `despawn`, `emit`). Ordinary expression macros
/// (`format!`, `vec!`, `matches!`, `t!`, `tr!`, ...) are allowed.
struct InlineBody<'a> {
    locals: &'a Locals,
    described: &'a Described,
    foreign: bool,
}

impl InlineBody<'_> {
    fn is_foreign_macro(path: &syn::Path) -> bool {
        path.segments.last().is_some_and(|s| {
            matches!(
                s.ident.to_string().as_str(),
                "ui" | "res" | "resources" | "query" | "entity" | "commands"
            )
        })
    }

    fn is_component_type(&self, ty: &syn::Type) -> bool {
        let syn::Type::Path(p) = ty else {
            return false;
        };
        let Some(last) = p.path.segments.last() else {
            return false;
        };
        let name = last.ident.to_string();
        (p.qself.is_none() && p.path.segments.len() == 1 && self.locals.is_component(&name))
            || self.described.components.contains(&name)
    }

    fn scan_tokens(&mut self, tokens: &proc_macro2::TokenStream) {
        use proc_macro2::TokenTree;
        let tts: Vec<TokenTree> = tokens.clone().into_iter().collect();
        for (i, tt) in tts.iter().enumerate() {
            match tt {
                TokenTree::Ident(id) => {
                    let foreign_macro = matches!(tts.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!')
                        && matches!(
                            id.to_string().as_str(),
                            "ui" | "res" | "resources" | "query" | "entity" | "commands"
                        );
                    self.foreign |= id == "cx" || foreign_macro;
                }
                TokenTree::Group(g) => self.scan_tokens(&g.stream()),
                _ => {}
            }
        }
    }
}

impl<'ast> syn::visit::Visit<'ast> for InlineBody<'_> {
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        fn peel(mut e: &syn::Expr) -> &syn::Expr {
            loop {
                e = match e {
                    syn::Expr::Paren(p) if p.attrs.is_empty() => &p.expr,
                    syn::Expr::Group(g) if g.attrs.is_empty() => &g.expr,
                    _ => return e,
                };
            }
        }
        let recv = peel(call.receiver.as_ref());
        // Builder command chain: `commands!().clipboard().copy(..)`
        if let syn::Expr::MethodCall(inner) = recv
            && inner.args.is_empty()
            && inner.turbofish.is_none()
            && call.turbofish.is_none()
            && let syn::Expr::Macro(mac) = peel(inner.receiver.as_ref())
            && crate::binding::is_event_commands(&mac.mac.path)
        {
            let empty_ok = mac
                .mac
                .parse_body::<crate::binding::EmptyCommandsRole>()
                .is_ok();
            let key = format!("{}.{}", inner.method, call.method);
            if empty_ok && self.described.commands.contains(&key) {
                for arg in &call.args {
                    self.visit_expr(arg);
                }
            } else {
                self.foreign = true;
            }
            return;
        }
        if let syn::Expr::Macro(mac) = recv
            && crate::binding::is_event_commands(&mac.mac.path)
        {
            let empty_ok = mac
                .mac
                .parse_body::<crate::binding::EmptyCommandsRole>()
                .is_ok();
            let method = call.method.to_string();
            let turbofish: Vec<&syn::Type> = call
                .turbofish
                .iter()
                .flat_map(|t| &t.args)
                .filter_map(|a| match a {
                    syn::GenericArgument::Type(ty) => Some(ty),
                    _ => None,
                })
                .collect();
            let allowed = empty_ok
                && match (method.as_str(), call.args.len(), turbofish.as_slice()) {
                    ("despawn", 1, []) | ("insert" | "emit", 2, []) => true,
                    ("remove", 1, [ty]) => self.is_component_type(ty),
                    (_, _, []) => self.described.commands.contains(&method),
                    _ => false,
                };
            if !allowed {
                self.foreign = true;
                return;
            }
            for arg in &call.args {
                self.visit_expr(arg);
            }
            return;
        }
        syn::visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if Self::is_foreign_macro(&mac.path) {
            self.foreign = true;
        } else {
            self.scan_tokens(&mac.tokens);
        }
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

/// Whether widget `name` shows pages it builds on `CreatePage` (`PageView`,
/// `NavigationStack`).
pub fn page_widget(name: &str) -> bool {
    matches!(name, "PageView" | "NavigationStack")
}

/// Whether widget `name` builds retained cells on `CreateCell`.
pub fn cell_widget(name: &str) -> bool {
    name == "LazyList"
}

/// The closure of `on CreateCell(..)`.
pub fn create_cell(e: &EventHandlerIr) -> Option<&syn::ExprClosure> {
    if e.qualifier.is_some() || e.name != "CreateCell" || !e.options.is_empty() {
        return None;
    }
    inline_closure(&e.callback)
}

/// The parameter of a `CreateCell` closure, its optional leading `let`
/// statements, and the tokens of the one `ui!` its body ends in.
pub fn cell_closure(
    c: &syn::ExprClosure,
) -> Option<(
    Option<syn::Ident>,
    Vec<syn::Stmt>,
    Vec<proc_macro2::TokenStream>,
)> {
    if c.asyncness.is_some()
        || c.constness.is_some()
        || c.movability.is_some()
        || c.lifetimes.is_some()
        || !matches!(c.output, syn::ReturnType::Default)
    {
        return None;
    }
    if let Some(block) = desugared_event_block(c) {
        let (ui_start, parts) = ui_body_split(block)?;
        let lets = block.stmts[..ui_start].to_vec();
        return Some((None, lets, parts));
    }
    let param = match c.inputs.iter().collect::<Vec<_>>()[..] {
        [] | [syn::Pat::Wild(_)] => None,
        [syn::Pat::Ident(pi)] if pi.by_ref.is_none() && pi.subpat.is_none() => {
            Some(pi.ident.clone())
        }
        [syn::Pat::Type(pt)] => {
            let syn::Pat::Ident(pi) = pt.pat.as_ref() else {
                return None;
            };
            if pi.by_ref.is_some() || pi.subpat.is_some() || !is_create_cell_event_type(&pt.ty) {
                return None;
            }
            Some(pi.ident.clone())
        }
        _ => return None,
    };
    match c.body.as_ref() {
        syn::Expr::Block(b) if b.attrs.is_empty() => {
            let (ui_start, parts) = ui_body_split(&b.block)?;
            let lets = b.block.stmts[..ui_start].to_vec();
            Some((param, lets, parts))
        }
        syn::Expr::Macro(m) if m.mac.path.is_ident("ui") => {
            Some((param, Vec::new(), vec![m.mac.tokens.clone()]))
        }
        _ => None,
    }
}

fn is_create_cell_event_type(ty: &syn::Type) -> bool {
    let syn::Type::Macro(m) = ty else {
        return false;
    };
    if !m.mac.path.is_ident("event") {
        return false;
    }
    let Ok(syn::Type::Path(p)) = syn::parse2::<syn::Type>(m.mac.tokens.clone()) else {
        return false;
    };
    p.path
        .segments
        .last()
        .is_some_and(|s| s.ident == "CreateCell" && s.arguments.is_empty())
}

/// The closure of `on CreatePage(..)`.
pub fn create_page(e: &EventHandlerIr) -> Option<&syn::ExprClosure> {
    if e.qualifier.is_some() || e.name != "CreatePage" || !e.options.is_empty() {
        return None;
    }
    inline_closure(&e.callback)
}

/// The parameter of a `CreatePage` closure, with the route type its
/// `event!(CreatePage<R>)` annotation names, its optional leading `let`
/// statements, and the tokens of the one `ui!` its body ends in.
pub fn page_closure(
    c: &syn::ExprClosure,
) -> Option<(
    Option<PageParam>,
    Vec<syn::Stmt>,
    Vec<proc_macro2::TokenStream>,
)> {
    if c.asyncness.is_some()
        || c.constness.is_some()
        || c.movability.is_some()
        || c.lifetimes.is_some()
        || !matches!(c.output, syn::ReturnType::Default)
    {
        return None;
    }
    if let Some(block) = desugared_event_block(c) {
        let (ui_start, parts) = ui_body_split(block)?;
        let lets = block.stmts[..ui_start].to_vec();
        return Some((None, lets, parts));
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
    match c.body.as_ref() {
        syn::Expr::Block(b) if b.attrs.is_empty() => {
            let (ui_start, parts) = ui_body_split(&b.block)?;
            let lets = b.block.stmts[..ui_start].to_vec();
            Some((param, lets, parts))
        }
        syn::Expr::Macro(m) if m.mac.path.is_ident("ui") => {
            Some((param, Vec::new(), vec![m.mac.tokens.clone()]))
        }
        _ => None,
    }
}

/// Unwrap the synthetic `move |event| { let _ = event; { .. } }` closure that
/// [`crate::ui::event_handler`] produces for block-form `on CreatePage { .. }`
/// and `on CreateCell { .. }`.
fn desugared_event_block(c: &syn::ExprClosure) -> Option<&syn::Block> {
    if c.capture.is_none() || c.inputs.len() != 1 {
        return None;
    }
    let syn::Pat::Ident(pi) = c.inputs.first()? else {
        return None;
    };
    if pi.ident != "event" {
        return None;
    }
    let syn::Expr::Block(outer) = c.body.as_ref() else {
        return None;
    };
    if outer.block.stmts.len() != 2 {
        return None;
    }
    let syn::Stmt::Local(discard) = &outer.block.stmts[0] else {
        return None;
    };
    if !matches!(discard.pat, syn::Pat::Wild(_)) {
        return None;
    }
    match &outer.block.stmts[1] {
        syn::Stmt::Expr(syn::Expr::Block(inner), None) => Some(&inner.block),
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

/// What gives the pages of page widget `w` their route type: its `page:` /
/// `path:` value, or the annotation of its `CreatePage` closure.
pub fn page_route(w: &WidgetNodeIr) -> Option<PageRoute<'_>> {
    let annotated = w
        .events
        .iter()
        .filter_map(create_page)
        .find_map(|c| page_closure(c).and_then(|(param, _, _)| param?.1));
    if let Some(ty) = annotated {
        return Some(PageRoute::Annotated(Box::new(ty)));
    }
    if w.name == "NavigationStack" {
        return w
            .attrs
            .iter()
            .find(|a| a.name.as_ref().is_some_and(|n| n == "path"))
            .map(|a| PageRoute::Path(&a.value));
    }
    w.attrs
        .iter()
        .find(|a| a.name.as_ref().is_some_and(|n| n == "page"))
        .map(|a| PageRoute::Page(&a.value))
}

/// See [`page_route`].
pub enum PageRoute<'a> {
    Annotated(Box<syn::Type>),
    /// The `page:` value of `PageView`, a route or an `Option` of one.
    Page(&'a syn::Expr),
    /// The `path:` value of `NavigationStack`, a `NavigationPath<R>` handle or
    /// an `Option` of one.
    Path(&'a syn::Expr),
}

/// Whether `tokens` start with a single-parameter closure `|param|` (or
/// `|mut param|`) that shadows `param` for the rest of the group.
pub fn shadows_closure_param(tokens: &[proc_macro2::TokenTree], param: &syn::Ident) -> bool {
    use proc_macro2::TokenTree;
    let bar = |t: &TokenTree| matches!(t, TokenTree::Punct(p) if p.as_char() == '|');
    match tokens {
        [a, TokenTree::Ident(id), b, ..] if bar(a) && bar(b) => id == param,
        [a, TokenTree::Ident(m), TokenTree::Ident(id), b, ..] if bar(a) && bar(b) && m == "mut" => {
            id == param
        }
        _ => false,
    }
}

/// Whether `tokens` read closure parameter `param` only as
/// `param.route()`.
pub fn reads_only_route(tokens: &proc_macro2::TokenStream, param: &syn::Ident) -> bool {
    use proc_macro2::TokenTree;
    let tokens: Vec<TokenTree> = tokens.clone().into_iter().collect();
    if shadows_closure_param(&tokens, param) {
        return true;
    }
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
fn lowered(w: &WidgetNodeIr, plan: &WidgetPlan<'_>, shape: &WidgetShape) -> bool {
    plan.errors.is_empty()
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
                (Binding::Static, Class::ComponentSetter) => component_widget(w),
                // A described widget's own field, or a name it does not
                // declare, which the typed front end reports.
                (Binding::Static, Class::Field | Class::Transform(_)) if described_widget(w) => {
                    true
                }
                (Binding::Static, Class::Field) => {
                    has_label(w)
                        || component_widget(w)
                        || (w.name == "PageView" && (a.name == "page" || a.name == "transition"))
                        || (w.name == "NavigationStack"
                            && (a.name == "path" || a.name == "transition"))
                }
                (
                    Binding::Static,
                    Class::Frame { .. }
                    | Class::Inset { .. }
                    | Class::AspectRatio
                    | Class::GridColumns
                    | Class::GridRowHeight
                    | Class::ColSpan
                    | Class::Gap
                    | Class::Border { .. }
                    | Class::OutlineShorthand { .. }
                    | Class::Outline(_),
                ) => true,
                // `id: "name"`, the widget's `NamedId`.
                (Binding::Static, Class::Id) => matches!(
                    a.value,
                    syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(_),
                        ..
                    })
                ),
                // A widget's `style:` preset and `class:` list.
                (Binding::Static | Binding::Reactive, Class::Preset | Class::Classes) => true,
                (Binding::Responsive, Class::ResponsivePreset(_) | Class::ResponsiveClasses(_)) => {
                    true
                }
                // A text widget's static text, its capacity and paragraph,
                // and its `$` text.
                (Binding::Static, Class::PrimaryText) => true,
                (
                    Binding::Static,
                    Class::Capacity { preedit: false }
                    | Class::Paragraph
                    | Class::ParagraphPart(_)
                    | Class::TextPath,
                ) => true,
                (Binding::Static, Class::Capacity { preedit: true }) => component_widget(w),
                (Binding::Reactive, Class::Bound(prop)) if prop.rust_name == "TextContent" => true,
                (Binding::Static, Class::Property(_)) => shape.props.contains(&a.name),
                (Binding::Responsive, Class::Responsive(..)) => shape.props.contains(&a.name),
                // A transform channel applies through its property.
                (Binding::Static | Binding::Reactive, Class::Transform(t)) => {
                    shape.props.contains(t.prop_name())
                }
                (Binding::Reactive, Class::Bound(prop))
                    if ["Page", "PageTransition"].contains(&prop.rust_name) =>
                {
                    page_widget(&w.name.to_string())
                }
                (Binding::Reactive, Class::BoundField) => {
                    shape.props.contains(&a.name)
                        || (w.name == "NavigationStack" && a.name == "path")
                }
                (Binding::Reactive, Class::Bound(prop)) => {
                    shape.props.contains(&a.name)
                        && !["TextContent", "Page", "PageTransition"].contains(&prop.rust_name)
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
pub(crate) fn has_label(w: &WidgetNodeIr) -> bool {
    mirui_schema::widget::widget_by_name(&w.name.to_string())
        .is_some_and(mirui_schema::widget::WidgetDescriptor::has_label)
}

/// A widget an API description gives and the framework's own widget table
/// does not: its component is inserted at its default value and its fields
/// are written through the description's props.
pub(crate) fn described_widget(w: &WidgetNodeIr) -> bool {
    w.kind == UiWidgetKind::Component
        && mirui_schema::widget::widget_by_name(&w.name.to_string()).is_none()
}

/// Whether widget `w` inserts a described component of its own, built
/// from its default with its fields written over it (`ProgressBar`).
pub(crate) fn component_widget(w: &WidgetNodeIr) -> bool {
    [
        "ProgressBar",
        "Slider",
        "Checkbox",
        "Switch",
        "Icon",
        "TextInput",
        "TabBar",
        "Canvas",
        "Image",
        "MirrorOf",
        "LazyList",
    ]
    .contains(&w.name.to_string().as_str())
}

/// A `ui!(compose Name ..)` item as typed code expands it: each
/// `p.get()` of a `prop!` parameter `p` read as `p`, which holds the
/// parameter's value.
pub fn niche_declaration(item: &syn::ItemMacro) -> Option<NicheDeclIr> {
    let decl = crate::niche::parse_declaration(item).ok()?;
    let props: BTreeSet<String> = decl
        .params
        .iter()
        .filter(|p| p.prop)
        .map(|p| p.name.to_string())
        .collect();
    let mut item = item.clone();
    item.mac.tokens = prop_reads(item.mac.tokens, &props);
    crate::niche::parse_declaration(&item).ok()
}

/// An argument read again wherever the template reads its parameter: no
/// method call or macro, so nothing it reads can change in between.
fn plain_argument(value: &syn::Expr) -> bool {
    #[derive(Default)]
    struct Reads(bool);
    impl<'ast> syn::visit::Visit<'ast> for Reads {
        fn visit_expr_method_call(&mut self, _: &'ast syn::ExprMethodCall) {
            self.0 = true;
        }
        fn visit_macro(&mut self, _: &'ast syn::Macro) {
            self.0 = true;
        }
        fn visit_expr_closure(&mut self, _: &'ast syn::ExprClosure) {
            self.0 = true;
        }
    }
    let mut reads = Reads::default();
    syn::visit::Visit::visit_expr(&mut reads, value);
    !reads.0
}

/// The slots `nodes` declare.
fn declared_slots(nodes: &[UiNodeIr], out: &mut BTreeSet<String>) {
    for node in nodes {
        match node {
            UiNodeIr::Niche(slot) => {
                if slot.is_declaration {
                    out.insert(slot.name.to_string());
                }
                declared_slots(&slot.body, out);
            }
            UiNodeIr::Widget(w) => declared_slots(&w.children, out),
            UiNodeIr::If(i) => i.branches.iter().for_each(|b| declared_slots(&b.body, out)),
            UiNodeIr::Match(m) => m.arms.iter().for_each(|a| declared_slots(&a.body, out)),
            _ => {}
        }
    }
}

/// `tokens` with each `p.get()` of a `prop!` parameter `p` read as `p`:
/// typed code holds a parameter's value, which `get` reads natively.
pub(crate) fn prop_reads(
    tokens: proc_macro2::TokenStream,
    props: &BTreeSet<String>,
) -> proc_macro2::TokenStream {
    use proc_macro2::{Delimiter, Group, TokenTree};
    if props.is_empty() {
        return tokens;
    }
    let tts: Vec<TokenTree> = tokens.into_iter().collect();
    let mut out: Vec<TokenTree> = Vec::with_capacity(tts.len());
    let punct =
        |t: Option<&TokenTree>, c: char| matches!(t, Some(TokenTree::Punct(p)) if p.as_char() == c);
    let mut i = 0;
    while i < tts.len() {
        match &tts[i] {
            TokenTree::Group(g) => {
                let mut group = Group::new(g.delimiter(), prop_reads(g.stream(), props));
                group.set_span(g.span());
                out.push(TokenTree::Group(group));
            }
            TokenTree::Ident(name)
                if props.contains(&name.to_string())
                    && !punct(out.last(), '.')
                    // Not a path segment (`a::name`); `field: name` is a read.
                    && !(punct(out.last(), ':') && punct(out.iter().rev().nth(1), ':'))
                    && punct(tts.get(i + 1), '.')
                    && matches!(tts.get(i + 2), Some(TokenTree::Ident(m)) if m == "get")
                    && matches!(tts.get(i + 3), Some(TokenTree::Group(g))
                        if g.delimiter() == Delimiter::Parenthesis && g.stream().is_empty()) =>
            {
                out.push(tts[i].clone());
                i += 3;
            }
            other => out.push(other.clone()),
        }
        i += 1;
    }
    out.into_iter().collect()
}

/// The declarations `block` registers, `with_widget(ui!(compose Name))`.
pub fn registered_niches(block: &syn::Block, out: &mut BTreeSet<String>) {
    struct Calls<'o>(&'o mut BTreeSet<String>);
    impl<'ast> syn::visit::Visit<'ast> for Calls<'_> {
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            if mac.path.is_ident("ui")
                && let Some(rest) = crate::niche::strip_compose_keyword(&mac.tokens)
                && let Ok(name) = syn::parse2::<syn::Ident>(rest)
            {
                self.0.insert(name.to_string());
            }
        }
    }
    syn::visit::Visit::visit_block(&mut Calls(out), block);
}
