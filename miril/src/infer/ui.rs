//! The `ui!` tree of a typed `#[compose]`: parsed with the shared `ui!`
//! grammar, each widget and prop resolved through the API catalog and each
//! attribute value checked against its prop's type.

use std::collections::BTreeSet;

use syn::ext::IdentExt;
use syn::spanned::Spanned;

use mirui_schema::api::{CallableRef, RouteKind, TyRef};
use mirui_schema::style::{StyleFieldId, StyleTarget};
use proc_macro2::{Group, TokenStream, TokenTree};

use super::expr::{FnCx, ValueTarget, err_expr, mk};
use crate::compose::{ComposeParamKind, parse_role_type};
use crate::diag::{Diagnostic, Span, codes};
use crate::hir::compose::{
    PageRoute, cell_closure, cell_widget, component_widget, create_cell, create_page,
    described_widget, has_label, page_closure, page_route, page_widget, prop_reads,
    reactive_control, route_call, shadows_closure_param,
};
use crate::hir::{DefId, ItemNode, NicheDef};
use crate::resolve::{Authored, Binding, Class, Inferred, Kind, WidgetDefault, WidgetPlan};
use crate::resolve_names::{ExternRes, Res};
use crate::thir::{
    Arm, Block, Callee, ConstructionKind, Expr, ExprKind, IntTy, LayoutDep, LocalId,
    NativeComposeArg, NativeComposeCall, NativeRef, PageBuild, Pat, PatKind, PropApply, Stmt,
    StyleBind, TrapKind, Ty, UiBind, UiBranches, UiCompose, UiEvent, UiHandler, UiListWalk, UiNode,
    UiProp, UiTree, UiWalk, WidgetNode,
};
use crate::ui::{
    ComposeCallIr, EventHandlerIr, IfNodeIr, MatchNodeIr, UiNodeIr, WalkNodeIr, WidgetNodeIr,
};

/// Resolve the author-visible name once. Only a native definition may supply
/// insertion, property and event calls, all from its own namespace.
#[derive(Clone, Copy)]
enum WidgetOwner {
    Local(DefId),
    Native(&'static str, &'static mirui_schema::api::WidgetDesc),
}
impl WidgetOwner {
    fn local(self) -> Option<DefId> {
        match self {
            Self::Local(id) => Some(id),
            Self::Native(..) => None,
        }
    }
    fn native(self) -> Option<(&'static str, &'static mirui_schema::api::WidgetDesc)> {
        match self {
            Self::Local(_) => None,
            Self::Native(ns, d) => Some((ns, d)),
        }
    }
}

/// A `ui!(compose ..)` instance whose template is being expanded: its
/// `@slot` fills and the scope they are written in.
pub(crate) struct NicheFrame {
    name: String,
    fills: std::collections::BTreeMap<String, Vec<UiNodeIr>>,
    module: crate::hir::DefId,
    file: crate::diag::FileId,
    scopes: Vec<Vec<(String, LocalId)>>,
    props: BTreeSet<String>,
    in_template: bool,
    /// The frames outside the instance.
    depth: usize,
}

impl FnCx<'_, '_> {
    /// The expression a `$` binding evaluates, as native `ui!` reads it:
    /// a bare path naming a `prop!` parameter reads its value directly,
    /// while any other bare path calls `.get()` (reading a `Signal<T>` or
    /// `Phrase`, and rejecting a plain non-signal parameter as native does).
    fn reactive_expr(&self, value: &syn::Expr) -> syn::Expr {
        if let syn::Expr::Path(p) = value
            && !p
                .path
                .get_ident()
                .is_some_and(|i| self.compose_props.contains(&i.to_string()))
        {
            return syn::parse_quote_spanned!(p.span()=> (#p).get());
        }
        value.clone()
    }

    /// The value of a `#[compose]` body (prelude statements/items and one
    /// `ui!` tree, directly or via `if`/`match`), of type `ret`: the
    /// [`ExprKind::Ui`] tree, in a block after the statements when there are
    /// any. Its `props` hold their values as they were given.
    pub fn compose_body(&mut self, block: &syn::Block, ret: &Ty, props: &BTreeSet<String>) -> Expr {
        let span = self.span(block);
        let Some((ui_start, tokens)) = crate::hir::compose::ui_body_split(block) else {
            self.error(
                codes::UNSUPPORTED_EXPR,
                span,
                "a `#[compose]` body is `let` statements and one `ui!`",
            );
            return err_expr(span);
        };
        let outer_module = self.module;
        if let Some(m) = self.cx.krate.block_module(span) {
            self.module = m;
        }
        let prelude = &block.stmts[..ui_start];
        // Local items (`const`, `use`, `fn`, types) were collected into this
        // block's hidden module by `blocks.rs`; filter them before rewriting
        // runtime statements (rewriting changes spans).
        let runtime_stmts: Vec<&syn::Stmt> = prelude
            .iter()
            .filter(|s| {
                !matches!(
                    s,
                    syn::Stmt::Item(item) if self.cx.krate.is_block_item(self.span(item))
                )
            })
            .collect();
        // `let v = animated!(transition, value);`, read as `v.get()`.
        let animated: BTreeSet<String> = runtime_stmts
            .iter()
            .filter_map(|s| animated_let(s))
            .map(|(n, _)| n)
            .collect();
        let parts: Vec<proc_macro2::TokenStream> = tokens
            .into_iter()
            .map(|t| self.animated_reads(prop_reads(t, props), &animated))
            .collect();
        let tree = match crate::ui::parse_ui_parts(&parts) {
            Ok(tree) => tree,
            Err(e) => {
                self.module = outer_module;
                let at = Span::of(self.file, e.span());
                self.error(codes::MACRO_EXPANSION, at, e.to_string());
                return err_expr(span);
            }
        };
        let saved_props = std::mem::replace(&mut self.compose_props, props.clone());
        if runtime_stmts.is_empty() {
            let nodes = self.ui_nodes(&tree.nodes);
            self.compose_props = saved_props;
            self.module = outer_module;
            return mk(
                ExprKind::Ui(Box::new(UiTree {
                    nodes,
                    preview_models: self.preview_models.take().unwrap_or_default(),
                })),
                ret.clone(),
                span,
            );
        }
        // `p.get()` of a `prop!` parameter reads its value here too.
        let lets: Vec<syn::Stmt> = runtime_stmts
            .into_iter()
            .map(|s| {
                let tokens = match animated_let(s) {
                    Some((name, mac)) => {
                        let name = syn::Ident::new(&name, mac.path.span());
                        let args = self.animated_reads(prop_reads(mac.tokens.clone(), props), &animated);
                        quote::quote_spanned!(mac.path.span()=> let #name = __mirui_animated!(#name, #args);)
                    }
                    None => self.animated_reads(prop_reads(quote::quote!(#s), props), &animated),
                };
                syn::parse2::<syn::Block>(quote::quote!({ #tokens }))
                    .ok()
                    .and_then(|b| b.stmts.into_iter().next())
                    .unwrap_or_else(|| s.clone())
            })
            .collect();
        self.scopes.push(Vec::new());
        self.composing = true;
        let lowered = self.stmts(&lets, Some(&Ty::Unit), span);
        self.composing = false;
        let ExprKind::Block(Block { stmts, .. }) = lowered.kind else {
            unreachable!("statements lower to a block");
        };
        let nodes = self.ui_nodes(&tree.nodes);
        self.scopes.pop();
        self.compose_props = saved_props;
        self.module = outer_module;
        let tree = mk(
            ExprKind::Ui(Box::new(UiTree {
                nodes,
                preview_models: self.preview_models.take().unwrap_or_default(),
            })),
            ret.clone(),
            span,
        );
        mk(
            ExprKind::Block(Block {
                stmts,
                tail: Some(Box::new(tree)),
            }),
            ret.clone(),
            span,
        )
    }

    fn ui_nodes(&mut self, nodes: &[UiNodeIr]) -> Vec<UiNode> {
        let outer = std::mem::replace(&mut self.id_lookups, true);
        let mut parent_reserves = self.parent_reserves.take();
        let mut first_reserves = self.reservations(nodes, &mut parent_reserves);
        let reserved = reserved_widgets(nodes);
        let mut out = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            match node {
                UiNodeIr::Widget(w) => {
                    let name = w.name.to_string();
                    let is_known_widget = !matches!(self.widget_owner(w), Ok(None));
                    let niche = (!is_known_widget)
                        .then(|| self.cx.krate.niches.iter().find(|n| n.name == name))
                        .flatten()
                        .cloned();
                    self.reserve_now = std::mem::take(&mut first_reserves);
                    self.reserved_widget = reserved[index].clone();
                    let built = match niche {
                        Some(niche) => {
                            if let Some(key) = self.reserved_widget.take() {
                                let at = self.span(&w.name);
                                self.push_diag(
                                    Diagnostic::error(
                                        codes::UNSUPPORTED_EXPR,
                                        at,
                                        format!(
                                            "the widget `{name}` named `{key}`, which an earlier sibling looks up with `id`, is not supported in a dynamic module yet"
                                        ),
                                    )
                                    .help("look it up from a later sibling, or wrap it in a widget such as `View`"),
                                );
                            }
                            self.ui_niche(w, &niche)
                        }
                        None => self.ui_widget(w),
                    };
                    self.reserve_now.clear();
                    self.reserved_widget = None;
                    if let Some(w) = built {
                        out.push(UiNode::Widget(w));
                    }
                }
                UiNodeIr::Niche(slot) => {
                    if let Some(w) = self.ui_slot(slot) {
                        out.push(UiNode::Widget(w));
                    }
                }
                UiNodeIr::If(i) => out.push(UiNode::Branches(self.ui_if(i))),
                UiNodeIr::Match(m) => out.push(UiNode::Branches(self.ui_match(m))),
                UiNodeIr::Compose(c) => out.extend(self.ui_compose(c)),
                UiNodeIr::Walk(w) => out.extend(self.ui_walk(w)),
                UiNodeIr::CodeBlock(tokens) => {
                    let at = self.span(tokens);
                    self.error(
                        codes::UNSUPPORTED_ITEM,
                        at,
                        "a code block inside `ui!` is not compiled by the typed pipeline yet",
                    );
                }
            }
        }
        self.parent_reserves = parent_reserves;
        self.id_lookups = outer;
        out
    }

    /// The reservations `nodes` need, as the native expansion makes them
    /// before its first node: the widgets with a literal `id:` that an
    /// earlier sibling looks up. Run by the first node when it is a widget
    /// (returned), else at the end of the enclosing widget's build.
    fn reservations(&mut self, nodes: &[UiNodeIr], parent: &mut Option<Vec<Expr>>) -> Vec<String> {
        let keys: Vec<String> = reserved_widgets(nodes).into_iter().flatten().collect();
        if keys.is_empty() {
            return keys;
        }
        if let Some(UiNodeIr::Widget(w)) = nodes.first()
            && !matches!(self.widget_owner(w), Ok(None))
        {
            return keys;
        }
        let span = nodes.first().map_or(Span::default(), |n| self.node_span(n));
        match parent {
            Some(steps) => {
                for key in &keys {
                    steps.extend(self.reserve_step(key, span));
                }
            }
            None => self.push_diag(
                Diagnostic::error(
                    codes::UNSUPPORTED_EXPR,
                    span,
                    format!(
                        "`{}` is looked up with `id` before it is built, outside the children of a widget",
                        keys.join("`, `")
                    ),
                )
                .help("put these nodes inside a widget such as `Column`, or start them with a widget"),
            ),
        }
        Vec::new()
    }

    fn node_span(&self, node: &UiNodeIr) -> Span {
        match node {
            UiNodeIr::Widget(w) => self.span(&w.name),
            UiNodeIr::Compose(c) => self.span(&c.function),
            UiNodeIr::Walk(w) => self.span(&w.variable),
            UiNodeIr::Niche(n) => self.span(&n.name),
            UiNodeIr::If(i) => i.branches[0]
                .condition
                .as_ref()
                .map_or(Span::default(), |c| self.span(c)),
            UiNodeIr::Match(m) => self.span(&m.scrutinee),
            UiNodeIr::CodeBlock(tokens) => self.span(tokens),
        }
    }

    /// `ReservedWidget::new(world, key)`: the entity registered under `key`
    /// before its widget is built.
    fn reserve_step(&mut self, key: &str, span: Span) -> Option<Expr> {
        let key = syn::LitStr::new(key, proc_macro2::Span::call_site());
        self.native_step(
            "__macro_support::widget::reserve",
            vec![StepArg::Value(Box::new(syn::parse_quote!(#key)))],
            &[],
            span,
        )
    }

    /// `id("name")` or `id(name)` in a value of a `ui!` tree: the widget
    /// registered under `name`, as the native expansion looks it up,
    /// `World::find_by_id(..).expect(..)`. `None` when the module defines
    /// an `id` of its own.
    pub(super) fn id_lookup(&mut self, c: &syn::ExprCall, span: Span) -> Option<Expr> {
        let [arg] = c.args.iter().collect::<Vec<_>>()[..] else {
            return None;
        };
        let key = crate::visit_id::extract_id_arg(arg)?;
        if self
            .cx
            .res
            .resolve_segments(
                self.module,
                &["id".to_string()],
                crate::resolve_names::Ns::Value,
            )
            .is_some()
        {
            return None;
        }
        Some(
            self.find_by_id(&key, span)
                .unwrap_or_else(|| err_expr(span)),
        )
    }

    fn find_by_id(&mut self, key: &str, span: Span) -> Option<Expr> {
        let lit = syn::LitStr::new(key, proc_macro2::Span::call_site());
        let found = self.native_step(
            "__macro_support::widget::find_by_id",
            vec![StepArg::Value(Box::new(syn::parse_quote!(#lit)))],
            &[],
            span,
        )?;
        let v = self.fresh_ident("id");
        let message = format!("ui!: id '{key}' not found in IdMap");
        let lookup: syn::Expr = syn::parse_quote!(#v.expect(#message));
        Some(self.with_bindings(vec![(v, found, false)], &lookup, None, span))
    }

    /// An `if`: its conditions in a cascade giving the index of the first
    /// arm whose condition holds, as the native expansion tests them, or
    /// `-1` when no arm does.
    fn ui_if(&mut self, i: &IfNodeIr) -> UiBranches {
        if i.reactive && i.branches.iter().any(|b| reactive_control(&b.body)) {
            let outer = i.branches[0].condition.as_ref().map(|c| self.span(c));
            let arms = i.branches.iter().map(|b| b.body.as_slice());
            self.uncontained(arms, outer, "a cached `if` branch");
        }
        let mut select: syn::Expr = syn::parse_quote!(-1);
        for (index, branch) in i.branches.iter().enumerate().rev() {
            let index = syn::LitInt::new(&index.to_string(), proc_macro2::Span::call_site());
            select = match &branch.condition {
                Some(cond) => {
                    let cond = if i.reactive {
                        self.reactive_expr(cond)
                    } else {
                        cond.clone()
                    };
                    syn::parse_quote!(if #cond { #index } else { #select })
                }
                None => syn::parse_quote!(#index),
            };
        }
        let select = self.expr(&select, Some(&Ty::Int(IntTy::I32)));
        let select = self.coerce(select, &Ty::Int(IntTy::I32));
        let arms = i.branches.iter().map(|b| self.ui_nodes(&b.body)).collect();
        UiBranches {
            reactive: i.reactive,
            select,
            arms,
            binds: vec![None; i.branches.len()],
        }
    }

    /// A `match`: the scrutinee matched against the arms' patterns in
    /// source order, giving the index of the arm that matches. An arm whose
    /// pattern binds matches the scrutinee again, irrefutably, to give the
    /// bindings their values.
    fn ui_match(&mut self, m: &MatchNodeIr) -> UiBranches {
        if m.reactive && m.arms.iter().any(|a| reactive_control(&a.body)) {
            let outer = Some(self.span(&m.scrutinee));
            let arms = m.arms.iter().map(|a| a.body.as_slice());
            self.uncontained(arms, outer, "a reactive `match` arm");
        }
        let scrutinee = if m.reactive {
            self.reactive_expr(&m.scrutinee)
        } else {
            m.scrutinee.clone()
        };
        let arms: Vec<syn::Arm> = m
            .arms
            .iter()
            .enumerate()
            .map(|(index, arm)| {
                let index = syn::LitInt::new(&index.to_string(), proc_macro2::Span::call_site());
                syn::Arm {
                    attrs: Vec::new(),
                    pat: arm.pat.clone(),
                    guard: None,
                    fat_arrow_token: Default::default(),
                    body: Box::new(syn::Expr::Lit(syn::ExprLit {
                        attrs: Vec::new(),
                        lit: syn::Lit::Int(index),
                    })),
                    comma: Some(Default::default()),
                }
            })
            .collect();
        let select = syn::Expr::Match(syn::ExprMatch {
            attrs: Vec::new(),
            match_token: Default::default(),
            expr: Box::new(scrutinee.clone()),
            brace_token: Default::default(),
            arms,
        });
        let select = self.expr(&select, Some(&Ty::Int(IntTy::I32)));
        let select = self.coerce(select, &Ty::Int(IntTy::I32));
        let mut arms = Vec::with_capacity(m.arms.len());
        let mut binds = Vec::with_capacity(m.arms.len());
        for arm in &m.arms {
            if !crate::hir::compose::pattern_binds(&arm.pat) {
                arms.push(self.ui_nodes(&arm.body));
                binds.push(None);
                continue;
            }
            let span = self.span(&arm.pat);
            self.scopes.push(Vec::new());
            let ty = self.vars.general();
            let init = self.expr(&scrutinee, Some(&ty));
            let init = self.coerce(init, &ty);
            let otherwise = Some(Box::new(mk(
                ExprKind::Trap(TrapKind::Unreachable, None),
                Ty::Never,
                span,
            )));
            let bind = self.let_rest(&arm.pat, &ty, Some(init), otherwise);
            let bind = Block {
                stmts: vec![bind],
                tail: None,
            };
            binds.push(Some(mk(ExprKind::Block(bind), Ty::Unit, span)));
            arms.push(self.ui_nodes(&arm.body));
            self.scopes.pop();
        }
        UiBranches {
            reactive: m.reactive,
            select,
            arms,
            binds,
        }
    }

    /// A `walk` over a `ModelList<M>` field (keyed by item identity via
    /// `BindListWalk`) or over an integer range.
    fn ui_walk(&mut self, w: &WalkNodeIr) -> Option<UiNode> {
        let at = self.span(&w.iterable);
        let variable = &w.variable;
        let mut iterable = &w.iterable;
        loop {
            iterable = match iterable {
                syn::Expr::Paren(p) => &p.expr,
                syn::Expr::Group(g) => &g.expr,
                syn::Expr::Block(b) => match &b.block.stmts[..] {
                    [syn::Stmt::Expr(e, None)] => e,
                    _ => break,
                },
                _ => break,
            };
        }
        let is_enumerate_or_into = matches!(
            iterable,
            syn::Expr::MethodCall(m)
                if m.args.is_empty() && (m.method == "enumerate" || m.method == "into_iter")
        );
        if !matches!(iterable, syn::Expr::Range(_)) {
            if !is_enumerate_or_into
                && let Some(node) = self.try_ui_collection_walk(w, iterable, at)
            {
                return node;
            }
            if !is_enumerate_or_into && let Some(node) = self.try_ui_list_walk(w, iterable, at) {
                return node;
            }
            if let Some(node) = self.try_ui_slice_walk(w, iterable, at) {
                return node;
            }
        }
        if let Some(key) = &w.key
            && !matches!(key, syn::Expr::Path(p) if p.path.is_ident(variable))
        {
            let at = self.span(key);
            self.push_diag(
                Diagnostic::error(
                    codes::UNSUPPORTED_EXPR,
                    at,
                    "dynamic modules reuse `walk` rows by index: `by` accepts only the loop variable",
                )
                .help(format!("write `by {variable}`, or leave `by` out")),
            );
            return None;
        }
        // A `$` row of several roots is rebuilt as a whole; inside it, rows of
        // their own or arms built from their bindings have no widget to
        // keep their place, as in the native expansion.
        if w.reactive
            && !matches!(&w.body[..], [UiNodeIr::Widget(_)])
            && let Some(span) = replacing_roots(&w.body).map(|e| self.span(e))
        {
            self.push_diag(
                Diagnostic::error(
                    codes::MACRO_EXPANSION,
                    span,
                    "reactive iteration directly inside a walk body needs a widget parent",
                )
                .help("put the inner `walk $` or binding `match $` inside a widget of the row, e.g. `Column { walk $ .. }`"),
            );
            return None;
        }
        let help = "walk a range of integers from a literal start, e.g. `0..rows.count()`; the rows are built by index";
        let range = match iterable {
            syn::Expr::Range(r) if r.end.is_some() => r,
            _ => {
                self.push_diag(
                    Diagnostic::error(
                        codes::UNSUPPORTED_EXPR,
                        at,
                        "a `walk` in a dynamic module iterates an integer range `start..end` or `start..=last`",
                    )
                    .help(help),
                );
                return None;
            }
        };
        let start: syn::Expr = match &range.start {
            None => syn::parse_quote!(0),
            Some(start) if literal_int(start) => (**start).clone(),
            Some(start) => {
                let at = self.span(start);
                self.push_diag(
                    Diagnostic::error(
                        codes::UNSUPPORTED_EXPR,
                        at,
                        "a `walk` in a dynamic module starts its range at an integer literal",
                    )
                    .help(help),
                );
                return None;
            }
        };
        let end = range.end.as_deref().expect("a range with an end");
        let one = matches!(range.limits, syn::RangeLimits::Closed(_)).then(|| quote::quote!(+ 1));
        let count: syn::Expr =
            syn::parse_quote_spanned!(end.span()=> (#end) as i32 - (#start) as i32 #one);
        let i32_ty = Ty::Int(IntTy::I32);
        let count = self.expr(&count, Some(&i32_ty));
        let count = self.coerce(count, &i32_ty);
        // The element type: the range end's, before the cast.
        let mut end_ty = &count;
        let elem = loop {
            match &end_ty.kind {
                ExprKind::Binary(_, lhs, _) => end_ty = lhs,
                ExprKind::Cast(inner) => break self.shallow(&inner.ty),
                _ => break self.shallow(&end_ty.ty),
            }
        };
        let elem = match elem {
            Ty::Int(k) => k,
            Ty::Error => return None,
            // An unsuffixed literal end: `i32`, as in native code.
            t if self.vars.is_int_var(&t) => IntTy::I32,
            t => {
                let shown = self.show(&t);
                self.push_diag(
                    Diagnostic::error(
                        codes::UNSUPPORTED_EXPR,
                        at,
                        format!("a `walk` iterates a range of integers, not of `{shown}`"),
                    )
                    .help(help),
                );
                return None;
            }
        };
        let span = self.span(variable);
        self.scopes.push(Vec::new());
        let starts_at_zero = matches!(&start, syn::Expr::Lit(l) if matches!(&l.lit, syn::Lit::Int(i) if i.base10_digits() == "0"));
        let (index, bind) = if elem == IntTy::I32 && starts_at_zero {
            let index = self.new_local(&variable.to_string(), i32_ty, false, span);
            self.bind_name(&variable.to_string(), index);
            (index, None)
        } else {
            let index = self.new_local("__mirui_walk_index", i32_ty, false, span);
            self.bind_name("__mirui_walk_index", index);
            let ty = syn::Ident::new(elem.name(), variable.span());
            let local: syn::Stmt = syn::parse_quote_spanned!(variable.span()=>
                let #variable: #ty = (__mirui_walk_index + (#start) as i32) as #ty;
            );
            let syn::Stmt::Local(local) = local else {
                unreachable!("a `let` parses as a local");
            };
            let bind = self.let_stmt(&local);
            let bind = Block {
                stmts: vec![bind],
                tail: None,
            };
            (index, Some(mk(ExprKind::Block(bind), Ty::Unit, span)))
        };
        let body = self.ui_nodes(&w.body);
        self.scopes.pop();
        Some(UiNode::Walk(UiWalk {
            reactive: w.reactive,
            count,
            index,
            bind,
            body,
        }))
    }

    /// Try lowering `w` as an index-driven `walk` over an array, slice, `Vec`,
    /// or `Cow<'static, [T]>`, including `.iter()`, `.into_iter()`, and
    /// `.iter().enumerate()`.
    fn try_ui_slice_walk(
        &mut self,
        w: &WalkNodeIr,
        iterable: &syn::Expr,
        _at: Span,
    ) -> Option<Option<UiNode>> {
        let (rest, enumerated) = match iterable {
            syn::Expr::MethodCall(m) if m.args.is_empty() && m.method == "enumerate" => {
                (m.receiver.as_ref(), true)
            }
            other => (other, false),
        };
        let (base_syn, explicit_iter, by_ref) = match rest {
            syn::Expr::MethodCall(m) if m.args.is_empty() && m.method == "iter" => {
                (m.receiver.as_ref(), true, true)
            }
            syn::Expr::MethodCall(m) if m.args.is_empty() && m.method == "into_iter" => {
                (m.receiver.as_ref(), true, false)
            }
            other => (other, false, false),
        };
        if enumerated && !explicit_iter {
            return None;
        }
        // Borrow `base_syn` directly when it is an index expression so range
        // slices (`a[lo..hi]`) hit `Expr::Reference`'s sub-slice path.
        let ref_base = syn::Expr::Reference(syn::ExprReference {
            attrs: Vec::new(),
            and_token: Default::default(),
            mutability: None,
            expr: Box::new(if matches!(base_syn, syn::Expr::Index(_)) {
                base_syn.clone()
            } else {
                syn::parse_quote_spanned!(base_syn.span()=> (#base_syn))
            }),
        });
        let probe_syn = if by_ref { &ref_base } else { base_syn };
        let prev_diags = self.cx.diags.error_count();
        let probe = self.expr(probe_syn, None);
        let mut inner = self.shallow(&probe.ty);
        let mut ref_depth = 0usize;
        while let Ty::Ref(_, next) = inner {
            ref_depth += 1;
            inner = self.shallow(&next);
        }
        let is_seq = matches!(
            inner,
            Ty::Array(..) | Ty::Slice(_) | Ty::Vec(_) | Ty::Cow(_)
        );
        if !is_seq {
            if self.cx.diags.error_count() > prev_diags {
                return Some(None);
            }
            return None;
        }
        let yields_ref = by_ref || ref_depth > 0;
        let variable = &w.variable;
        if let Some(key) = &w.key {
            let valid_key = enumerated
                && matches!(
                    key,
                    syn::Expr::Field(f)
                        if matches!(f.base.as_ref(), syn::Expr::Path(p) if p.path.is_ident(variable))
                            && matches!(&f.member, syn::Member::Unnamed(i) if i.index == 0)
                );
            if !valid_key {
                let kat = self.span(key);
                let (msg, help) = if enumerated {
                    (
                        format!(
                            "dynamic modules reuse `walk` rows by index: `by` accepts only `{variable}.0` for `.enumerate()`"
                        ),
                        format!("write `by {variable}.0`, or leave `by` out"),
                    )
                } else {
                    (
                        "dynamic modules reuse `walk` rows by index: `by` accepts only the loop variable"
                            .to_string(),
                        "leave `by` out, or walk `.iter().enumerate()` with `by entry.0`"
                            .to_string(),
                    )
                };
                self.push_diag(Diagnostic::error(codes::UNSUPPORTED_EXPR, kat, msg).help(help));
                return Some(None);
            }
        }
        if w.reactive
            && !matches!(&w.body[..], [UiNodeIr::Widget(_)])
            && let Some(span) = replacing_roots(&w.body).map(|e| self.span(e))
        {
            self.push_diag(
                Diagnostic::error(
                    codes::MACRO_EXPANSION,
                    span,
                    "reactive iteration directly inside a walk body needs a widget parent",
                )
                .help("put the inner `walk $` or binding `match $` inside a widget of the row, e.g. `Column { walk $ .. }`"),
            );
            return Some(None);
        }
        let i32_ty = Ty::Int(IntTy::I32);
        let count_syn: syn::Expr =
            syn::parse_quote_spanned!(base_syn.span()=> (#ref_base).len() as i32);
        let count = self.expr(&count_syn, Some(&i32_ty));
        let count = self.coerce(count, &i32_ty);

        let span = self.span(variable);
        self.scopes.push(Vec::new());
        let index = self.new_local("__mirui_walk_index", i32_ty, false, span);
        self.bind_name("__mirui_walk_index", index);
        let src_stmt: syn::Stmt = if yields_ref {
            syn::parse_quote_spanned!(base_syn.span()=> let __mirui_walk_src = #ref_base;)
        } else {
            syn::parse_quote_spanned!(base_syn.span()=> let __mirui_walk_src = #base_syn;)
        };
        let elem_ty = match &inner {
            Ty::Array(e, _) | Ty::Slice(e) | Ty::Vec(e) => Some(self.vars.resolve(e, &mut false)),
            _ => None,
        };
        let needs_clone = !yields_ref
            && elem_ty.as_ref().is_some_and(|e| {
                !matches!(e, Ty::Str | Ty::Ref(false, _) | Ty::Error | Ty::Infer(_))
                    && !self.cx.is_copy(e)
            });
        let var_stmt: syn::Stmt = match (yields_ref, enumerated, needs_clone) {
            (true, true, _) => syn::parse_quote_spanned!(variable.span()=>
                let #variable = (__mirui_walk_index as usize, &__mirui_walk_src[__mirui_walk_index as usize]);
            ),
            (true, false, _) => syn::parse_quote_spanned!(variable.span()=>
                let #variable = &__mirui_walk_src[__mirui_walk_index as usize];
            ),
            (false, true, true) => syn::parse_quote_spanned!(variable.span()=>
                let #variable = (__mirui_walk_index as usize, __mirui_walk_src[__mirui_walk_index as usize].clone());
            ),
            (false, false, true) => syn::parse_quote_spanned!(variable.span()=>
                let #variable = __mirui_walk_src[__mirui_walk_index as usize].clone();
            ),
            (false, true, false) => syn::parse_quote_spanned!(variable.span()=>
                let #variable = (__mirui_walk_index as usize, __mirui_walk_src[__mirui_walk_index as usize]);
            ),
            (false, false, false) => syn::parse_quote_spanned!(variable.span()=>
                let #variable = __mirui_walk_src[__mirui_walk_index as usize];
            ),
        };
        let syn::Stmt::Local(src_local) = src_stmt else {
            unreachable!("a `let` parses as a local");
        };
        let syn::Stmt::Local(var_local) = var_stmt else {
            unreachable!("a `let` parses as a local");
        };
        let src_bind = self.let_stmt(&src_local);
        let var_bind = self.let_stmt(&var_local);
        let bind = mk(
            ExprKind::Block(Block {
                stmts: vec![src_bind, var_bind],
                tail: None,
            }),
            Ty::Unit,
            span,
        );
        let body = self.ui_nodes(&w.body);
        self.scopes.pop();
        Some(Some(UiNode::Walk(UiWalk {
            reactive: w.reactive,
            count,
            index,
            bind: Some(bind),
            body,
        })))
    }

    /// Try lowering `w` as a keyed `walk` over a `ModelList<M>` field:
    /// `owner.items().entries() with entry by entry.0`, `owner.items().iter() with item`,
    /// or `owner.items() with item`. Returns `None` when `iterable` is not a
    /// `ModelList` expression (so the caller falls back to integer-range checks).
    fn try_ui_list_walk(
        &mut self,
        w: &WalkNodeIr,
        iterable: &syn::Expr,
        at: Span,
    ) -> Option<Option<UiNode>> {
        let (list_syn, entries) = match iterable {
            syn::Expr::MethodCall(m) if m.args.is_empty() && m.method == "entries" => {
                (m.receiver.as_ref(), true)
            }
            syn::Expr::MethodCall(m) if m.args.is_empty() && m.method == "iter" => {
                (m.receiver.as_ref(), false)
            }
            other => (other, false),
        };
        // Probe without emitting errors if it is not a `ModelList` at all.
        if matches!(
            list_syn,
            syn::Expr::Index(ix) if matches!(ix.index.as_ref(), syn::Expr::Range(_))
        ) {
            return None;
        }
        let prev_diags = self.cx.diags.error_count();
        let list_expr = self.expr(list_syn, None);
        let list_ty = self.shallow(&list_expr.ty);
        let Ty::ModelList(item_ty, true) = list_ty else {
            if self.cx.diags.error_count() == prev_diags {
                return None;
            }
            return Some(None);
        };
        let variable = &w.variable;
        if let Some(key) = &w.key {
            let valid_entry_key = entries
                && matches!(
                    key,
                    syn::Expr::Field(f)
                        if matches!(f.base.as_ref(), syn::Expr::Path(p) if p.path.is_ident(variable))
                            && matches!(&f.member, syn::Member::Unnamed(i) if i.index == 0)
                );
            if !valid_entry_key {
                let kat = self.span(key);
                let msg = if entries {
                    format!(
                        "`walk` over `entries()` keys rows by item identity: write `by {variable}.0` or leave `by` out"
                    )
                } else {
                    "`walk` over a `ModelList` keys rows by item identity automatically; omit `by`"
                        .to_string()
                };
                self.error(codes::UNSUPPORTED_EXPR, kat, msg);
                return Some(None);
            }
        }
        if !matches!(&w.body[..], [UiNodeIr::Widget(_)])
            && let Some(span) = replacing_roots(&w.body).map(|e| self.span(e))
        {
            self.push_diag(
                Diagnostic::error(
                    codes::MACRO_EXPANSION,
                    span,
                    "reactive iteration directly inside a walk body needs a widget parent",
                )
                .help("put the inner `walk $` or binding `match $` inside a widget of the row, e.g. `Column { walk $ .. }`"),
            );
            return Some(None);
        }
        let ExprKind::Field(owner_box, field_idx) = list_expr.kind.clone() else {
            self.push_diag(
                Diagnostic::error(
                    codes::UNSUPPORTED_EXPR,
                    at,
                    "a `walk` over a `ModelList` must name a model's owned list field (e.g. `owner.items().entries()`)",
                )
                .help("pass the owning model and walk `owner.items()` or `owner.items().entries()`"),
            );
            return Some(None);
        };
        let owner_ty = self.shallow(&owner_box.ty);
        let owner_adt = match owner_ty.peel_refs() {
            Ty::Adt(id) if self.cx.def(*id).attrs.model => *id,
            _ => {
                self.error(
                    codes::UNSUPPORTED_EXPR,
                    at,
                    "a `walk` over a `ModelList` requires a `#[model]` owner",
                );
                return Some(None);
            }
        };
        let owner_expr = match &owner_box.kind {
            ExprKind::Deref(inner) if matches!(self.shallow(&inner.ty), Ty::Ref(_, _)) => {
                (**inner).clone()
            }
            _ => mk(
                ExprKind::Ref(false, owner_box),
                Ty::Ref(false, Box::new(Ty::Adt(owner_adt))),
                at,
            ),
        };
        let var_span = self.span(variable);
        let item_ref_ty = Ty::Ref(false, item_ty.clone());
        self.scopes.push(Vec::new());
        let (item_local, bind) = if !entries {
            let local = self.new_local(&variable.to_string(), item_ref_ty, false, var_span);
            self.bind_name(&variable.to_string(), local);
            (local, None)
        } else {
            let item_local =
                self.new_local("__mirui_walk_item", item_ref_ty.clone(), false, var_span);
            let id_ty = self.mirui_extern_ty("ModelItemId", var_span);
            let entry_ty = Ty::Tuple(vec![id_ty.clone(), item_ref_ty.clone()]);
            let entry_local =
                self.new_local(&variable.to_string(), entry_ty.clone(), false, var_span);
            self.bind_name(&variable.to_string(), entry_local);
            let id_local = self.new_local("__mirui_walk_id", id_ty.clone(), false, var_span);
            let id_opt = mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic("ModelList::id_of".into()),
                    args: vec![
                        list_expr,
                        mk(ExprKind::Local(item_local), item_ref_ty.clone(), var_span),
                    ],
                },
                Ty::Option(Box::new(id_ty.clone())),
                var_span,
            );
            let id_val = mk(
                ExprKind::Match {
                    scrutinee: Box::new(id_opt),
                    arms: vec![
                        Arm {
                            pat: Pat {
                                kind: PatKind::LangVariant {
                                    variant: 1,
                                    value: Some(Box::new(Pat {
                                        kind: PatKind::Binding {
                                            local: id_local,
                                            by_ref: None,
                                            sub: None,
                                        },
                                        ty: id_ty.clone(),
                                        span: var_span,
                                    })),
                                },
                                ty: Ty::Option(Box::new(id_ty.clone())),
                                span: var_span,
                            },
                            guard: None,
                            body: mk(ExprKind::Local(id_local), id_ty.clone(), var_span),
                        },
                        Arm {
                            pat: Pat {
                                kind: PatKind::LangVariant {
                                    variant: 0,
                                    value: None,
                                },
                                ty: Ty::Option(Box::new(id_ty.clone())),
                                span: var_span,
                            },
                            guard: None,
                            body: mk(
                                ExprKind::Trap(TrapKind::UnwrapNone, None),
                                Ty::Never,
                                var_span,
                            ),
                        },
                    ],
                },
                id_ty,
                var_span,
            );
            let tuple = mk(
                ExprKind::Tuple(vec![
                    id_val,
                    mk(ExprKind::Local(item_local), item_ref_ty, var_span),
                ]),
                entry_ty.clone(),
                var_span,
            );
            let bind_stmt = Stmt::Let {
                pat: Pat {
                    kind: PatKind::Binding {
                        local: entry_local,
                        by_ref: None,
                        sub: None,
                    },
                    ty: entry_ty,
                    span: var_span,
                },
                init: Some(tuple),
                otherwise: None,
            };
            let bind = mk(
                ExprKind::Block(Block {
                    stmts: vec![bind_stmt],
                    tail: None,
                }),
                Ty::Unit,
                var_span,
            );
            (item_local, Some(bind))
        };
        let body = self.ui_nodes(&w.body);
        self.scopes.pop();
        Some(Some(UiNode::ListWalk(UiListWalk {
            owner: owner_expr,
            owner_adt,
            field: field_idx,
            item: item_local,
            bind,
            body,
        })))
    }

    /// Try lowering `w` as an index-driven `walk` over a live `ModelMap<K, M>`
    /// (`.keys()`, `.values()`, `.entries()`, `.items()`, `.iter()`) or
    /// `ModelSet<K>` (`.keys()`, `.values()`, `.items()`, `.to_vec()`, `.iter()`).
    fn try_ui_collection_walk(
        &mut self,
        w: &WalkNodeIr,
        iterable: &syn::Expr,
        at: Span,
    ) -> Option<Option<UiNode>> {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Mode {
            Keys,
            Values,
            Entries,
            Items,
            Iter,
            Direct,
        }
        let (col_syn, mode) = match iterable {
            syn::Expr::MethodCall(m) if m.args.is_empty() && m.method == "keys" => {
                (m.receiver.as_ref(), Mode::Keys)
            }
            syn::Expr::MethodCall(m) if m.args.is_empty() && m.method == "to_vec" => {
                (m.receiver.as_ref(), Mode::Keys)
            }
            syn::Expr::MethodCall(m) if m.args.is_empty() && m.method == "values" => {
                (m.receiver.as_ref(), Mode::Values)
            }
            syn::Expr::MethodCall(m) if m.args.is_empty() && m.method == "entries" => {
                (m.receiver.as_ref(), Mode::Entries)
            }
            syn::Expr::MethodCall(m) if m.args.is_empty() && m.method == "items" => {
                (m.receiver.as_ref(), Mode::Items)
            }
            syn::Expr::MethodCall(m) if m.args.is_empty() && m.method == "iter" => {
                (m.receiver.as_ref(), Mode::Iter)
            }
            other => (other, Mode::Direct),
        };
        if matches!(
            col_syn,
            syn::Expr::Index(ix) if matches!(ix.index.as_ref(), syn::Expr::Range(_))
        ) {
            return None;
        }
        let prev_diags = self.cx.diags.error_count();
        let col_expr = self.expr(col_syn, None);
        let col_ty = self.shallow(&col_expr.ty);
        let is_map = match &col_ty {
            Ty::ModelMap(_, _, true) => true,
            Ty::ModelSet(_, true) => false,
            _ => {
                if self.cx.diags.error_count() == prev_diags {
                    return None;
                }
                return Some(None);
            }
        };
        if !is_map && mode == Mode::Entries {
            self.push_diag(
                Diagnostic::error(
                    codes::UNSUPPORTED_EXPR,
                    at,
                    "`ModelSet` has no `.entries()` iterator",
                )
                .help("walk `.keys()`, `.values()`, `.to_vec()`, or `.items()` instead"),
            );
            return Some(None);
        }
        let variable = &w.variable;
        if let Some(key) = &w.key {
            let valid_key = match (is_map, mode) {
                (true, Mode::Entries | Mode::Iter) => matches!(
                    key,
                    syn::Expr::Field(f)
                        if matches!(f.base.as_ref(), syn::Expr::Path(p) if p.path.is_ident(variable))
                            && matches!(&f.member, syn::Member::Unnamed(i) if i.index == 0)
                ),
                _ => {
                    let matches_var = |e: &syn::Expr| -> bool {
                        match e {
                            syn::Expr::Path(p) => p.path.is_ident(variable),
                            syn::Expr::Unary(u) if matches!(u.op, syn::UnOp::Deref(_)) => {
                                matches!(u.expr.as_ref(), syn::Expr::Path(p) if p.path.is_ident(variable))
                            }
                            syn::Expr::MethodCall(m)
                                if m.args.is_empty() && m.method == "clone" =>
                            {
                                matches!(m.receiver.as_ref(), syn::Expr::Path(p) if p.path.is_ident(variable))
                            }
                            _ => false,
                        }
                    };
                    matches_var(key)
                }
            };
            if !valid_key {
                let kat = self.span(key);
                let msg = if is_map && matches!(mode, Mode::Entries | Mode::Iter) {
                    format!(
                        "`walk` over this map collection accepts `by {variable}.0` or omitting `by`"
                    )
                } else {
                    format!("`walk` over this collection accepts `by {variable}` or omitting `by`")
                };
                self.error(codes::UNSUPPORTED_EXPR, kat, msg);
                return Some(None);
            }
        }
        if w.reactive
            && !matches!(&w.body[..], [UiNodeIr::Widget(_)])
            && let Some(span) = replacing_roots(&w.body).map(|e| self.span(e))
        {
            self.push_diag(
                Diagnostic::error(
                    codes::MACRO_EXPANSION,
                    span,
                    "reactive iteration directly inside a walk body needs a widget parent",
                )
                .help("put the inner `walk $` or binding `match $` inside a widget of the row, e.g. `Column { walk $ .. }`"),
            );
            return Some(None);
        }

        let i32_ty = Ty::Int(IntTy::I32);
        let len_intr = if is_map {
            "ModelMap::len"
        } else {
            "ModelSet::len"
        };
        let len_expr = mk(
            ExprKind::Call {
                callee: Callee::Intrinsic(len_intr.into()),
                args: vec![col_expr],
            },
            Ty::usize(),
            at,
        );
        let count = mk(ExprKind::Cast(Box::new(len_expr)), i32_ty.clone(), at);

        let span = self.span(variable);
        self.scopes.push(Vec::new());
        let index = self.new_local("__mirui_walk_index", i32_ty, false, span);
        self.bind_name("__mirui_walk_index", index);

        let col_stmt: syn::Stmt =
            syn::parse_quote_spanned!(col_syn.span()=> let __mirui_walk_col = #col_syn;);
        let syn::Stmt::Local(col_local) = col_stmt else {
            unreachable!("a `let` parses as a local");
        };
        let col_bind = self.let_stmt(&col_local);

        let mut bind_stmts = vec![col_bind];
        let extra_stmts: Vec<syn::Stmt> = if is_map {
            match mode {
                Mode::Keys => vec![syn::parse_quote_spanned!(variable.span()=>
                    let #variable = __mirui_walk_col.key_at(__mirui_walk_index as usize).unwrap();
                )],
                Mode::Values | Mode::Items | Mode::Direct => {
                    vec![syn::parse_quote_spanned!(variable.span()=>
                        let #variable = __mirui_walk_col.value_at(__mirui_walk_index as usize).unwrap();
                    )]
                }
                Mode::Entries => vec![
                    syn::parse_quote_spanned!(variable.span()=>
                        let __mirui_walk_item = __mirui_walk_col.value_at(__mirui_walk_index as usize).unwrap();
                    ),
                    syn::parse_quote_spanned!(variable.span()=>
                        let __mirui_walk_id = __mirui_walk_col.id_of(__mirui_walk_item).unwrap();
                    ),
                    syn::parse_quote_spanned!(variable.span()=>
                        let #variable = (__mirui_walk_id, __mirui_walk_item);
                    ),
                ],
                Mode::Iter => vec![
                    syn::parse_quote_spanned!(variable.span()=>
                        let __mirui_walk_key = __mirui_walk_col.key_at(__mirui_walk_index as usize).unwrap();
                    ),
                    syn::parse_quote_spanned!(variable.span()=>
                        let __mirui_walk_item = __mirui_walk_col.value_at(__mirui_walk_index as usize).unwrap();
                    ),
                    syn::parse_quote_spanned!(variable.span()=>
                        let #variable = (&__mirui_walk_key, __mirui_walk_item);
                    ),
                ],
            }
        } else {
            match mode {
                Mode::Iter => vec![
                    syn::parse_quote_spanned!(variable.span()=>
                        let __mirui_walk_key = __mirui_walk_col.key_at(__mirui_walk_index as usize).unwrap();
                    ),
                    syn::parse_quote_spanned!(variable.span()=>
                        let #variable = &__mirui_walk_key;
                    ),
                ],
                _ => vec![syn::parse_quote_spanned!(variable.span()=>
                    let #variable = __mirui_walk_col.key_at(__mirui_walk_index as usize).unwrap();
                )],
            }
        };
        for stmt in extra_stmts {
            let syn::Stmt::Local(local) = stmt else {
                unreachable!("a `let` parses as a local");
            };
            bind_stmts.push(self.let_stmt(&local));
        }

        let bind = mk(
            ExprKind::Block(Block {
                stmts: bind_stmts,
                tail: None,
            }),
            Ty::Unit,
            span,
        );
        let body = self.ui_nodes(&w.body);
        self.scopes.pop();
        Some(Some(UiNode::Walk(UiWalk {
            reactive: w.reactive,
            count,
            index,
            bind: Some(bind),
            body,
        })))
    }

    /// A call of a `#[compose]` of the module. Given its arguments' values,
    /// it is mounted under the enclosing node as the native call mounts it.
    /// Given a live `prop!` value (`$ value`, or a `prop!` parameter that
    /// is live itself), its tree is expanded in place, as a niche template
    /// is: its parameters are locals given the arguments, read again by
    /// each of its values, so a live one follows the caller's value.
    fn ui_compose(&mut self, c: &ComposeCallIr) -> Vec<UiNode> {
        let at = self.span(&c.function);
        let name = c.function.to_string();
        if self
            .cx
            .res
            .lookup_name(self.module, &name, crate::resolve_names::Ns::Value)
            .is_none()
            && let Some(path) = self.cx.res.foreign_import(&name)
        {
            let path = path.to_string();
            self.push_diag(
                Diagnostic::error(
                    codes::UNSUPPORTED_EXPR,
                    at,
                    format!(
                        "`{name}` (`{path}`) is not a local `#[compose]` or a described native `#[compose(export)]`"
                    ),
                )
                .help(
                    "register the host or extension crate's `NativeApi` description with the compiler for a native `#[compose(export)]`, or define the compose in this module",
                ),
            );
            return Vec::new();
        }
        let path: syn::Path = c.function.clone().into();
        let def = match self.resolve_value_path(&path, at) {
            Some(ValueTarget::Res(Res::Def(def)))
                if self.cx.def(def).kind == crate::hir::DefKind::Fn
                    && self.cx.def(def).attrs.compose =>
            {
                def
            }
            Some(ValueTarget::Res(Res::Extern(ExternRes::Callable(ns, id)))) => {
                if let Some(CallableRef::ComposeMount(desc)) = self.cx.catalog.callable(ns, id) {
                    return self.ui_native_compose(c, ns, id, desc, at);
                }
                self.error(
                    codes::UNRESOLVED_NAME,
                    at,
                    format!("`{name}` is not a `#[compose]`"),
                );
                return Vec::new();
            }
            // Reported where the path failed to resolve.
            None => return Vec::new(),
            Some(_) => {
                self.error(
                    codes::UNRESOLVED_NAME,
                    at,
                    format!("`{name}` is not a `#[compose]` of this module"),
                );
                return Vec::new();
            }
        };
        if !c.children.is_empty() {
            self.push_diag(
                Diagnostic::error(
                    codes::UNSUPPORTED_EXPR,
                    at,
                    format!("the compose call `{name}` takes no children"),
                )
                .help(format!(
                    "pass what it shows as arguments, or write the children inside `{name}`"
                )),
            );
            return Vec::new();
        }
        let (sig, block) = match &self.cx.def(def).node {
            ItemNode::Fn {
                sig,
                body: Some(body),
            } => (sig.clone(), body.clone()),
            _ => return Vec::new(),
        };
        let mut params = Vec::new();
        for input in &sig.inputs {
            let syn::FnArg::Typed(pt) = input else {
                continue;
            };
            let syn::Pat::Ident(pi) = pt.pat.as_ref() else {
                continue;
            };
            match parse_role_type(&pt.ty) {
                Ok(
                    kind @ (ComposeParamKind::ModelRead(_)
                    | ComposeParamKind::Prop(_)
                    | ComposeParamKind::Plain(_)),
                ) => params.push((pi.ident.clone(), kind)),
                _ => {
                    self.error(
                        codes::UNSUPPORTED_EXPR,
                        at,
                        format!(
                            "`{name}` takes `{}`, which a compose call does not pass",
                            pi.ident
                        ),
                    );
                    return Vec::new();
                }
            }
        }
        if params.len() != c.args.len() {
            self.error(
                codes::WRONG_ARG_COUNT,
                at,
                format!(
                    "this function takes {} argument{} but {} argument{} supplied",
                    params.len(),
                    if params.len() == 1 { "" } else { "s" },
                    c.args.len(),
                    if c.args.len() == 1 { " was" } else { "s were" },
                ),
            );
            return Vec::new();
        }
        let tys = self.cx.fn_sig(def, None).params;
        let live: BTreeSet<String> = self
            .inlined_composes
            .last()
            .map(|(_, live)| live.clone())
            .unwrap_or_default();
        let forwards_live = |arg: &crate::ui::ComposeArgIr| matches!(&arg.expr, syn::Expr::Path(p) if p.path.get_ident().is_some_and(|i| live.contains(&i.to_string())));
        let lives: Vec<bool> = c
            .args
            .iter()
            .map(|a| a.reactive || forwards_live(a))
            .collect();
        for ((param, kind), (arg, live)) in params.iter().zip(c.args.iter().zip(&lives)) {
            if *live && !matches!(kind, ComposeParamKind::Prop(_)) {
                let at = self.span(&arg.expr);
                self.push_diag(
                    Diagnostic::error(
                        codes::TYPE_MISMATCH,
                        at,
                        format!(
                            "`$` passes a live value, and `{param}` is not a `prop!` parameter"
                        ),
                    )
                    .help(format!(
                        "declare `{param}: prop!(T)`, or pass the value without `$`"
                    )),
                );
                return Vec::new();
            }
        }
        if !lives.iter().any(|l| *l) {
            let mut args = Vec::new();
            for (((param, kind), ty), arg) in params.iter().zip(&tys).zip(&c.args) {
                let value = if matches!(kind, ComposeParamKind::Prop(_)) && *ty == Ty::String {
                    let raw = self.expr(&arg.expr, None);
                    if matches!(self.shallow(&raw.ty), Ty::Ref(false, ref inner) if matches!(**inner, Ty::Str))
                    {
                        let sp = raw.span;
                        mk(
                            ExprKind::Call {
                                callee: Callee::Intrinsic("String::from".into()),
                                args: vec![raw],
                            },
                            Ty::String,
                            sp,
                        )
                    } else {
                        self.coerce(raw, ty)
                    }
                } else {
                    let value = self.expr(&arg.expr, Some(ty));
                    self.coerce(value, ty)
                };
                let is_singleton_model = matches!(kind, ComposeParamKind::ModelRead(_))
                    && match ty {
                        Ty::Ref(_, inner) => match inner.as_ref() {
                            Ty::Adt(id) => !self.cx.is_dynamic_model(*id),
                            Ty::Model(m) => m.desc.is_host_singleton(),
                            _ => false,
                        },
                        Ty::Model(m) => m.desc.is_host_singleton(),
                        _ => false,
                    };
                if is_singleton_model {
                    // The module's one instance of the model, which
                    // `name` reads itself (passed directly, via `.clone()`,
                    // or through an owned child getter).
                    fn is_singleton_model_expr(e: &Expr) -> bool {
                        match &e.kind {
                            ExprKind::Local(_) | ExprKind::Error => true,
                            ExprKind::Ref(false, inner) | ExprKind::Deref(inner) => {
                                is_singleton_model_expr(inner)
                            }
                            ExprKind::Field(base, _) => is_singleton_model_expr(base),
                            ExprKind::Block(b) => {
                                b.stmts.iter().all(|s| match s {
                                    Stmt::Let {
                                        init: Some(init), ..
                                    } => is_singleton_model_expr(init),
                                    Stmt::Let { init: None, .. } => true,
                                    _ => false,
                                }) && b.tail.as_deref().is_some_and(is_singleton_model_expr)
                            }
                            _ => false,
                        }
                    }
                    // An owned preview value passed by reference supplies
                    // the initial fields. Forwarded handles already own a slot.
                    let mut source = &value;
                    while let ExprKind::Ref(false, inner) | ExprKind::Deref(inner) = &source.kind {
                        source = inner;
                    }
                    if let ExprKind::Local(local) = source.kind
                        && let Ty::Adt(adt) = self.shallow(&self.locals[local.0 as usize].ty)
                        && let Some(models) = &mut self.preview_models
                    {
                        if let Some(&(previous, _)) = models.iter().find(|(_, ty)| *ty == adt) {
                            if local != previous {
                                self.error(codes::UNSUPPORTED_EXPR, value.span,
                                    "this preview binds two different values to the same singleton model type");
                            }
                        } else {
                            models.push((local, adt));
                        }
                    }
                    if !is_singleton_model_expr(&value) {
                        let at = self.span(&arg.expr);
                        self.push_diag(
                            Diagnostic::error(
                                codes::UNSUPPORTED_EXPR,
                                at,
                                format!(
                                    "dynamic modules pass `{param}` a model parameter of the caller"
                                ),
                            )
                            .help("pass the `model!` parameter as it is"),
                        );
                    }
                    continue;
                }
                args.push(value);
            }
            let callee = self.cx.instance(def, None);
            return vec![UiNode::Compose(UiCompose {
                callee,
                args,
                span: at,
            })];
        }
        if self.inlined_composes.iter().any(|(d, _)| *d == def) {
            self.error(
                codes::UNSUPPORTED_EXPR,
                at,
                format!("`{name}` given a live value expands in place, and it calls itself"),
            );
            return Vec::new();
        }
        let Some((ui_start, tokens)) = crate::hir::compose::ui_body_split(&block) else {
            return Vec::new();
        };
        let has_runtime_prelude = block.stmts[..ui_start]
            .iter()
            .any(|s| !matches!(s, syn::Stmt::Item(_)));
        if has_runtime_prelude {
            let at = self.span(&c.args[lives.iter().position(|l| *l).unwrap_or(0)].expr);
            self.push_diag(
                Diagnostic::error(
                    codes::UNSUPPORTED_EXPR,
                    at,
                    format!("dynamic modules do not pass a live `$` value to `{name}`, which declares `let` bindings"),
                )
                .help(format!("compute the bindings in the caller and pass them to `{name}`, or pass the value without `$`")),
            );
            return Vec::new();
        }
        let span = at;
        let mut stmts = Vec::new();
        let mut bound = Vec::new();
        let mut live_props = BTreeSet::new();
        for ((((param, kind), ty), arg), live) in params.iter().zip(&tys).zip(&c.args).zip(&lives) {
            // A value given once is read again by each of the callee's
            // values: it may only be one no read can change.
            if !live && !matches!(kind, ComposeParamKind::ModelRead(_)) && !stable(&arg.expr) {
                let at = self.span(&arg.expr);
                self.push_diag(
                    Diagnostic::error(
                        codes::UNSUPPORTED_EXPR,
                        at,
                        format!("`{name}` is expanded in place for its live argument, and `{param}` is read again by each of its values"),
                    )
                    .help("pass a literal, a parameter or a `let` of the caller here, or this value with `$` to a `prop!` parameter"),
                );
                return Vec::new();
            }
            if *live {
                live_props.insert(param.to_string());
            }
            let arg_expr = if arg.reactive {
                self.reactive_expr(&arg.expr)
            } else {
                arg.expr.clone()
            };
            let value = self.expr(&arg_expr, Some(ty));
            let value = self.coerce(value, ty);
            let local = self.new_local(&param.to_string(), ty.clone(), false, span);
            bound.push((param.to_string(), local));
            stmts.push(Stmt::Let {
                pat: Pat {
                    kind: PatKind::Binding {
                        local,
                        by_ref: None,
                        sub: None,
                    },
                    ty: ty.clone(),
                    span,
                },
                init: Some(value),
                otherwise: None,
            });
        }
        let props = prop_params(&sig);
        let parts: Vec<proc_macro2::TokenStream> =
            tokens.into_iter().map(|t| prop_reads(t, &props)).collect();
        let tree = match crate::ui::parse_ui_parts(&parts) {
            Ok(tree) => tree,
            Err(e) => {
                let at = Span::of(self.cx.def(def).file, e.span());
                self.error(codes::MACRO_EXPANSION, at, e.to_string());
                return Vec::new();
            }
        };
        let (mut module, file) = (self.cx.def(def).module, self.cx.def(def).file);
        if let Some(m) = self.cx.krate.block_module(Span::of_node(file, &block)) {
            module = m;
        }
        let module = std::mem::replace(&mut self.module, module);
        let file = std::mem::replace(&mut self.file, file);
        let scopes = std::mem::replace(&mut self.scopes, vec![bound]);
        let saved_props = std::mem::replace(&mut self.compose_props, props);
        self.inlined_composes.push((def, live_props));
        let nodes = self.ui_nodes(&tree.nodes);
        self.inlined_composes.pop();
        self.compose_props = saved_props;
        self.module = module;
        self.file = file;
        self.scopes = scopes;
        let select: syn::Expr = syn::parse_quote!(0);
        let select = self.expr(&select, Some(&Ty::Int(IntTy::I32)));
        let select = self.coerce(select, &Ty::Int(IntTy::I32));
        vec![UiNode::Branches(UiBranches {
            reactive: false,
            select,
            arms: vec![nodes],
            binds: vec![Some(mk(
                ExprKind::Block(Block { stmts, tail: None }),
                Ty::Unit,
                span,
            ))],
        })]
    }

    /// A call of a described native `#[compose(export)]` inside `ui!`.
    fn ui_native_compose(
        &mut self,
        c: &ComposeCallIr,
        namespace: &'static str,
        id: u16,
        desc: &'static mirui_schema::api::ComposeDesc,
        at: Span,
    ) -> Vec<UiNode> {
        let name = c.function.to_string();
        if !c.children.is_empty() {
            self.push_diag(
                Diagnostic::error(
                    codes::UNSUPPORTED_EXPR,
                    at,
                    format!("the compose call `{name}` takes no children"),
                )
                .help(format!(
                    "pass what it shows as arguments, or write the children inside `{name}`"
                )),
            );
            return Vec::new();
        }
        if desc.params.len() != c.args.len() {
            self.error(
                codes::WRONG_ARG_COUNT,
                at,
                format!(
                    "this function takes {} argument{} but {} argument{} supplied",
                    desc.params.len(),
                    if desc.params.len() == 1 { "" } else { "s" },
                    c.args.len(),
                    if c.args.len() == 1 { " was" } else { "s were" },
                ),
            );
            return Vec::new();
        }
        let live: BTreeSet<String> = self
            .inlined_composes
            .last()
            .map(|(_, live)| live.clone())
            .unwrap_or_default();
        let forwards_live = |arg: &crate::ui::ComposeArgIr| {
            matches!(&arg.expr, syn::Expr::Path(p)
                if p.path.get_ident().is_some_and(|i| live.contains(&i.to_string())))
        };
        let mut args = Vec::with_capacity(desc.params.len());
        for (param, arg) in desc.params.iter().zip(&c.args) {
            let arg_span = self.span(&arg.expr);
            let is_live = arg.reactive || forwards_live(arg);
            if let Some(inner_ref) = mirui_schema::api::prop_inner(&param.ty) {
                let inner_ty = self.cx.ty_from_ref(inner_ref, arg_span);
                let eval_expr = if arg.reactive {
                    self.reactive_expr(&arg.expr)
                } else {
                    arg.expr.clone()
                };
                let value = self.expr(&eval_expr, Some(&inner_ty));
                // `Prop<String>` implements `From<&str>` as well as `From<String>`.
                let value = if inner_ty == Ty::String
                    && matches!(self.shallow(&value.ty), Ty::Ref(_, inner) if *inner == Ty::Str)
                {
                    self.ui_value_of(value, &inner_ty)
                } else {
                    self.coerce(value, &inner_ty)
                };
                let value = match inner_ref {
                    TyRef::String => super::expr::literal_string(value),
                    _ => value,
                };
                let prop_set = if is_live {
                    let Some(setter) = self
                        .cx
                        .catalog
                        .find_compose_prop_set(namespace, desc.name, param.name)
                    else {
                        self.error(
                            codes::UNRESOLVED_NAME,
                            arg_span,
                            format!(
                                "prop setter for `{namespace}::{}::{}` is missing from the API catalog",
                                desc.name, param.name
                            ),
                        );
                        return Vec::new();
                    };
                    let Some(setter_id) = setter.id else {
                        return Vec::new();
                    };
                    Some(NativeRef {
                        namespace: setter.namespace,
                        id: setter_id,
                        item: setter.item,
                    })
                } else {
                    None
                };
                args.push(NativeComposeArg { value, prop_set });
            } else {
                if is_live {
                    self.push_diag(
                        Diagnostic::error(
                            codes::TYPE_MISMATCH,
                            arg_span,
                            format!(
                                "`$` passes a live value, and `{}` is not a `prop!` parameter",
                                param.name
                            ),
                        )
                        .help(format!(
                            "declare `{}: prop!(T)`, or pass the value without `$`",
                            param.name
                        )),
                    );
                    return Vec::new();
                }
                let value = if let TyRef::Into(target) = param.ty {
                    self.native_into_arg(&arg.expr, target, arg_span)
                } else {
                    let mut t = self.cx.ty_from_ref(&param.ty, arg_span);
                    if let (TyRef::Named(_), Ty::Model(m)) = (&param.ty, &mut t) {
                        m.prepared = false;
                    }
                    let v = self.expr_coerce(&arg.expr, &t);
                    match param.ty {
                        TyRef::String => super::expr::literal_string(v),
                        _ => v,
                    }
                };
                args.push(NativeComposeArg {
                    value,
                    prop_set: None,
                });
            }
        }
        vec![UiNode::NativeCompose(NativeComposeCall {
            span: at,
            mount: NativeRef {
                namespace,
                id,
                item: CallableRef::ComposeMount(desc),
            },
            args,
        })]
    }

    /// Evaluate a `@` layout-responsive expression with its dependency locals
    /// in scope as `Fixed`.
    fn layout_eval<T>(
        &mut self,
        layout: &crate::layout::LayoutValue,
        at: Span,
        eval: impl FnOnce(&mut Self, &syn::Expr) -> Option<T>,
    ) -> Option<(T, Vec<LayoutDep>)> {
        let mut layout = layout.clone();
        let capacity = 4;
        if layout.dependencies.len() > capacity {
            self.error(
                codes::UNSUPPORTED_EXPR,
                at,
                format!("a `@` value reads at most {capacity} layout sizes"),
            );
            return None;
        }
        let fixed = self.lower_ty(&syn::parse_quote!(::mirui::types::Fixed));
        let outer = std::mem::replace(&mut self.scopes, vec![Vec::new()]);
        let mut deps = Vec::with_capacity(layout.dependencies.len());
        let mut replacements = Vec::with_capacity(layout.dependencies.len());
        for (i, dep) in layout.dependencies.iter().enumerate() {
            let name = format!("__mirui_layout_value_{i}");
            let local = self.new_local(&name, fixed.clone(), false, at);
            self.bind_name(&name, local);
            replacements.push((dep.binding_key(), syn::Ident::new(&name, dep.span)));
            deps.push(LayoutDep {
                source: match &dep.source {
                    crate::layout::Source::SelfNode => crate::thir::LayoutDepSource::SelfNode,
                    crate::layout::Source::Parent => crate::thir::LayoutDepSource::Parent,
                    crate::layout::Source::Named(n) => {
                        crate::thir::LayoutDepSource::Named(n.clone())
                    }
                },
                height: dep.axis == crate::layout::Axis::Height,
                local,
            });
        }
        let value = match layout.rewrite_body(&replacements) {
            Ok(()) => {
                let body = syn::Expr::Block(syn::ExprBlock {
                    attrs: Vec::new(),
                    label: None,
                    block: layout.body.clone(),
                });
                eval(self, &body)
            }
            Err(e) => {
                let at = Span::of(self.file, e.span());
                self.error(codes::UNSUPPORTED_EXPR, at, e.to_string());
                None
            }
        };
        self.scopes = outer;
        Some((value?, deps))
    }

    /// A `@` value: its body, with each size it reads a `Fixed` local, as
    /// the native expansion binds `__layout_values.get(i)`, converted into
    /// the prop's type with `Into::into`. The native body is a `fn`, which
    /// sees no local of the compose.
    fn layout_value(
        &mut self,
        layout: &crate::layout::LayoutValue,
        ty: &Ty,
        at: Span,
    ) -> Option<(Expr, Vec<LayoutDep>)> {
        self.layout_eval(layout, at, |this, body| Some(this.ui_value(body, ty)))
    }

    /// The native expansion's error for `$` control flow directly inside
    /// the arms of a `$ if` or `$ match` (`place`), at the first such node.
    fn uncontained<'a>(
        &mut self,
        arms: impl Iterator<Item = &'a [UiNodeIr]>,
        outer: Option<Span>,
        place: &str,
    ) {
        let at = arms
            .flat_map(|body| body.iter())
            .find(|n| reactive_control(std::slice::from_ref(*n)))
            .map(|n| match n {
                UiNodeIr::If(i) => i
                    .branches
                    .first()
                    .and_then(|b| b.condition.as_ref())
                    .map(|c| self.span(c)),
                UiNodeIr::Match(m) => Some(self.span(&m.scrutinee)),
                _ => None,
            });
        let Some(span) = at.flatten().or(outer) else {
            return;
        };
        self.push_diag(
            Diagnostic::error(
                codes::MACRO_EXPANSION,
                span,
                format!("reactive control flow directly inside {place} needs a widget parent"),
            )
            .help("put the inner `$` control flow inside a widget of the arm, e.g. `Column { if $ .. { .. } }`"),
        );
    }

    /// An instance of a `ui!(compose ..)` declaration, as the native
    /// expansion builds it: a `View` with the instance's other attributes,
    /// holding the template, then the instance's other children. The
    /// template is the declaration module's code: its parameters are
    /// locals given the arguments (or their type's default), read again
    /// by each value of the template; each `@@slot` is a `View` holding
    /// the instance's `@slot` fill, which is the caller's code, or the
    /// slot's own default.
    fn ui_niche(&mut self, w: &WidgetNodeIr, niche: &NicheDef) -> Option<WidgetNode> {
        let decl = crate::hir::compose::niche_declaration(&niche.item)?;
        let span = self.span(&w.name);
        if !self.cx.krate.installed_niches.contains(&niche.name) {
            self.error(
                codes::UNSUPPORTED_ITEM,
                span,
                format!(
                    "widget `{}` is not registered; register it with `with_widget(ui!(compose {}))`",
                    niche.name, niche.name
                ),
            );
            return None;
        }
        if self.niche_frames.iter().any(|f| f.name == niche.name) {
            self.error(
                codes::UNSUPPORTED_ITEM,
                span,
                format!(
                    "recursive `ui!(compose {})` template expansion is not supported",
                    niche.name
                ),
            );
            return None;
        }
        let mut declared_slots = BTreeSet::new();
        let mut slot_error = None;
        fn scan_niche_slots(
            nodes: &[UiNodeIr],
            conditional: bool,
            declared: &mut BTreeSet<String>,
            error: &mut Option<String>,
        ) {
            for node in nodes {
                match node {
                    UiNodeIr::Niche(slot) if slot.is_declaration => {
                        let sname = slot.name.to_string();
                        if conditional {
                            *error = Some(format!(
                                "slot `@@{sname}` cannot be declared inside conditional or loop nodes"
                            ));
                            return;
                        }
                        if !declared.insert(sname.clone()) {
                            *error = Some(format!("duplicate slot declaration `@@{sname}`"));
                            return;
                        }
                        scan_niche_slots(&slot.body, conditional, declared, error);
                    }
                    UiNodeIr::Niche(slot) => {
                        scan_niche_slots(&slot.body, conditional, declared, error);
                    }
                    UiNodeIr::Widget(w) => {
                        scan_niche_slots(&w.children, conditional, declared, error)
                    }
                    UiNodeIr::If(i) => {
                        for b in &i.branches {
                            scan_niche_slots(&b.body, true, declared, error);
                        }
                    }
                    UiNodeIr::Match(m) => {
                        for a in &m.arms {
                            scan_niche_slots(&a.body, true, declared, error);
                        }
                    }
                    UiNodeIr::Walk(w) => scan_niche_slots(&w.body, true, declared, error),
                    _ => {}
                }
            }
        }
        scan_niche_slots(&decl.nodes, false, &mut declared_slots, &mut slot_error);
        if let Some(msg) = slot_error {
            self.error(codes::UNSUPPORTED_ITEM, span, msg);
            return None;
        }
        let param = |n: &str| decl.params.iter().any(|p| p.name == n);
        let mut view = w.clone();
        view.name = syn::Ident::new("View", w.name.span());
        view.widget_id = Some(mirui_schema::widget::WidgetId::View);
        view.kind = crate::ui::UiWidgetKind::Layout;
        view.children = Vec::new();
        view.remove_attrs(param);
        let mut node = self.ui_widget(&view)?;
        let plan = w.resolve();
        let arguments: Vec<(String, &syn::Expr, bool)> = plan
            .authored()
            .filter(|(a, _)| param(&a.name))
            .map(|(a, _)| (a.name.clone(), a.value, a.binding == Binding::Reactive))
            .collect();
        let mut stmts = Vec::new();
        let mut bound = Vec::new();
        for p in &decl.params {
            let ty = self.in_niche_scope(niche, |f| f.lower_ty(&p.ty));
            let value = match arguments.iter().find(|(n, _, _)| p.name == n) {
                Some((_, arg, reactive)) => {
                    if *reactive && !p.prop {
                        let at = self.span(arg);
                        self.error(
                            codes::TYPE_MISMATCH,
                            at,
                            format!(
                                "`$` passes a live value, and `{}` is not a `prop!` parameter",
                                p.name
                            ),
                        );
                    }
                    let arg_expr = if *reactive {
                        self.reactive_expr(arg)
                    } else {
                        (*arg).clone()
                    };
                    self.ui_value(&arg_expr, &ty)
                }
                None => {
                    let pty = &p.ty;
                    let default: syn::Expr =
                        syn::parse_quote!(<#pty as ::core::default::Default>::default());
                    self.in_niche_scope(niche, |f| {
                        let v = f.expr(&default, Some(&ty));
                        f.coerce(v, &ty)
                    })
                }
            };
            let name = p.name.to_string();
            let local = self.new_local(&name, ty.clone(), false, span);
            bound.push((name, local));
            stmts.push(Stmt::Let {
                pat: Pat {
                    kind: PatKind::Binding {
                        local,
                        by_ref: None,
                        sub: None,
                    },
                    ty,
                    span,
                },
                init: Some(value),
                otherwise: None,
            });
        }
        let mut fills = std::collections::BTreeMap::new();
        let mut appended = Vec::new();
        for child in &w.children {
            match child {
                UiNodeIr::Niche(fill) if !fill.is_declaration => {
                    let fname = fill.name.to_string();
                    if !declared_slots.contains(&fname) {
                        let at = self.span(&fill.name);
                        self.error(
                            codes::UNRESOLVED_NAME,
                            at,
                            format!("widget `{}` has no slot `@{fname}`", niche.name),
                        );
                        continue;
                    }
                    fills.insert(fname, fill.body.clone());
                }
                other => appended.push(other.clone()),
            }
        }
        self.niche_frames.push(NicheFrame {
            name: niche.name.clone(),
            fills,
            module: self.module,
            file: self.file,
            scopes: self.scopes.clone(),
            props: self.compose_props.clone(),
            in_template: self.in_niche_template,
            depth: self.niche_frames.len(),
        });
        let template_props: BTreeSet<String> = decl
            .params
            .iter()
            .filter(|p| p.prop)
            .map(|p| p.name.to_string())
            .collect();
        let module = std::mem::replace(&mut self.module, niche.module);
        let file = std::mem::replace(&mut self.file, niche.file);
        let scopes = std::mem::replace(&mut self.scopes, vec![bound]);
        let saved_props = std::mem::replace(&mut self.compose_props, template_props);
        let saved_in_template = std::mem::replace(&mut self.in_niche_template, true);
        let template = self.ui_nodes(&decl.nodes);
        self.in_niche_template = saved_in_template;
        self.compose_props = saved_props;
        self.module = module;
        self.file = file;
        self.scopes = scopes;
        self.niche_frames.pop();
        let mut children = if stmts.is_empty() {
            template
        } else {
            let select: syn::Expr = syn::parse_quote!(0);
            let select = self.expr(&select, Some(&Ty::Int(IntTy::I32)));
            let select = self.coerce(select, &Ty::Int(IntTy::I32));
            let binds = Block { stmts, tail: None };
            vec![UiNode::Branches(UiBranches {
                reactive: false,
                select,
                arms: vec![template],
                binds: vec![Some(mk(ExprKind::Block(binds), Ty::Unit, span))],
            })]
        };
        children.extend(self.ui_nodes(&appended));
        node.children = children;
        Some(node)
    }

    /// `@@name` in a template: a `View` holding the fill of the instance
    /// being expanded, in the caller's scope, or the slot's default.
    fn ui_slot(&mut self, slot: &crate::ui::NicheNodeIr) -> Option<WidgetNode> {
        let span = self.span(&slot.name);
        if !slot.is_declaration {
            self.error(
                codes::UNSUPPORTED_ITEM,
                span,
                format!(
                    "slot fill `@{}` must be a direct child of a `ui!(compose ..)` widget",
                    slot.name
                ),
            );
            return None;
        }
        if !self.in_niche_template {
            self.error(
                codes::UNSUPPORTED_ITEM,
                span,
                format!(
                    "slot declaration `@@{}` is only valid inside a `ui!(compose ..)` template",
                    slot.name
                ),
            );
            return None;
        }
        let view = match crate::ui::parse_ui(quote::quote!(View {})).map(|t| t.nodes) {
            Ok(nodes) => match nodes.into_iter().next() {
                Some(UiNodeIr::Widget(w)) => w,
                _ => return None,
            },
            Err(_) => return None,
        };
        let mut node = self.ui_widget(&view)?;
        let fill = self
            .niche_frames
            .last()
            .and_then(|f| f.fills.get(&slot.name.to_string()).cloned());
        node.children = match fill {
            Some(body) => {
                let frame = self.niche_frames.pop().expect("a fill has its frame");
                let inner = self.niche_frames.split_off(frame.depth);
                let module = std::mem::replace(&mut self.module, frame.module);
                let file = std::mem::replace(&mut self.file, frame.file);
                let scopes = std::mem::replace(&mut self.scopes, frame.scopes.clone());
                let saved_props = std::mem::replace(&mut self.compose_props, frame.props.clone());
                let saved_in_template =
                    std::mem::replace(&mut self.in_niche_template, frame.in_template);
                let children = self.ui_nodes(&body);
                self.in_niche_template = saved_in_template;
                self.compose_props = saved_props;
                self.module = module;
                self.file = file;
                self.scopes = scopes;
                self.niche_frames.extend(inner);
                self.niche_frames.push(frame);
                children
            }
            None => self.ui_nodes(&slot.body),
        };
        Some(node)
    }

    /// `f` run in the scope of the module declaring `niche`.
    fn in_niche_scope<R>(&mut self, niche: &NicheDef, f: impl FnOnce(&mut Self) -> R) -> R {
        let module = std::mem::replace(&mut self.module, niche.module);
        let file = std::mem::replace(&mut self.file, niche.file);
        let scopes = std::mem::take(&mut self.scopes);
        let out = f(self);
        self.module = module;
        self.file = file;
        self.scopes = scopes;
        out
    }

    /// Whether the catalog describes widget `name`.
    fn widget_owner(&self, w: &WidgetNodeIr) -> Result<Option<WidgetOwner>, String> {
        let name = w.name.unraw().to_string();
        let (namespace, canonical) = if let Some(id) = w.widget_id {
            (
                FRAMEWORK,
                mirui_schema::widget::widget_by_id(id)
                    .expect("built-in widget")
                    .name,
            )
        } else {
            match self.cx.res.widget_type(self.module, &name)? {
                Some(Res::Def(id))
                    if self.cx.def(id).kind == crate::hir::DefKind::Struct
                        && self.cx.def(id).attrs.component =>
                {
                    return Ok(Some(WidgetOwner::Local(id)));
                }
                Some(Res::Extern(ExternRes::Type(ns, ty))) => (ns, ty.name),
                _ => return Ok(None),
            }
        };
        let Some(api) = self.cx.catalog.description(namespace) else {
            return Ok(None);
        };
        let mut matches = api.widgets.iter().filter(|item| item.name == canonical);
        let Some(widget) = matches.next() else {
            return Ok(None);
        };
        if matches.next().is_some() {
            return Err(format!("duplicate widget `{namespace}::{canonical}`"));
        }
        Ok(Some(WidgetOwner::Native(namespace, widget)))
    }

    fn ui_widget(&mut self, w: &WidgetNodeIr) -> Option<WidgetNode> {
        let name = w.name.to_string();
        let span = self.span(&w.name);
        let owner = match self.widget_owner(w) {
            Ok(Some(owner)) => owner,
            other => {
                let message = other.err().unwrap_or_else(|| {
                    let target = self.cx.res.foreign_import(&name).unwrap_or(&name);
                    format!("no widget `{target}` in the API catalog or current scope")
                });
                self.error(codes::UNRESOLVED_NAME, span, message);
                return None;
            }
        };
        let local_comp = owner.local();
        let entity_ty = self.entity_ty(span)?;
        let plan = w.resolve();
        for err in &plan.errors {
            let at = Span::of(self.file, err.span());
            self.error(codes::MACRO_EXPANSION, at, err.to_string());
        }
        // What the lowering does not apply is reported, not dropped.
        for (authored, at) in plan.authored() {
            if w.widget_id
                .and_then(mirui_schema::widget::widget_by_id)
                .is_some_and(|desc| desc.rejects_text_attr(&authored.name))
            {
                let at = Span::of(self.file, at);
                self.push_diag(
                    Diagnostic::error(
                        codes::UNSUPPORTED_EXPR,
                        at,
                        format!(
                            "`{name}` has no `{}` attribute; share a document with `[TextEditing::new(..)]`",
                            authored.name
                        ),
                    )
                    .help("bind a `TextDocument` with `[TextEditing::new(doc)]` instead"),
                );
                continue;
            }
            if !lowers(w, authored, local_comp.is_some()) {
                let at = Span::of(self.file, at);
                let form = match authored.binding {
                    Binding::Static => "",
                    Binding::Reactive => "a `$` ",
                    Binding::Responsive => "a `@` ",
                };
                self.push_diag(
                    Diagnostic::error(
                        codes::UNSUPPORTED_EXPR,
                        at,
                        format!(
                            "{form}`{}` on `{name}` is not supported in a dynamic module yet",
                            authored.name
                        ),
                    )
                    .help(match authored.class {
                        Class::LayoutText => {
                            "give the widget a `Text (..)` child, which shows the same text"
                        }
                        Class::Image => {
                            "give the widget an `Image (..)` child, which shows the same image"
                        }
                        _ => "set it in native code, or leave it out of the dynamic module",
                    }),
                );
            }
        }
        let parent = self.new_local("__mirui_parent", entity_ty.clone(), false, span);
        let entity = self.new_local("__mirui_widget", entity_ty, true, span);
        let route = page_widget(&name)
            .then(|| self.page_route(w, &plan, span))
            .flatten();
        let mut components = Vec::new();
        let mut build = self.ui_build(
            w,
            &plan,
            parent,
            entity,
            route.as_ref().map(|r| &r.0),
            owner,
            &mut components,
            span,
        );
        let class_bind = self.class_bind(&plan, parent, entity).map(Box::new);
        let style_bind = self.style_bind(w, &plan, parent, entity);
        let text_bind = self.text_bind(w, &plan, parent, entity).map(Box::new);
        let mut props = Vec::new();
        // An attachment can also be supplied by a requirement. Resolve once
        // per type after all the rows, including repeated inserts, are in place.
        for (index, (id, _)) in components.iter().enumerate() {
            let Some(members) = self.cx.constraints.get(id).cloned() else {
                continue;
            };
            if components[..index].iter().any(|(prior, _)| prior == id) {
                continue;
            }
            let inputs = (local_comp == Some(*id)).then_some(&plan);
            if let Some(prop) = self.local_constraint_binding(*id, entity, inputs, &members, span) {
                props.push(prop);
            }
        }
        let constraints = local_comp.and_then(|id| self.cx.constraints.get(&id).cloned());
        for (authored, at) in plan.authored() {
            let at = Span::of(self.file, at);
            // `page:` / `path:` and `transition:` of a page widget
            // (`PageView` / `NavigationStack`), through the setters of its
            // route type.
            if let Some((route, page_value)) = &route {
                let is_stack = name == "NavigationStack";
                let setter = match (is_stack, authored.name.as_str()) {
                    (false, "page") => Some("set_page"),
                    (false, "transition") => Some("set_page_transition"),
                    (true, "path") => Some("set_stack_path"),
                    (true, "transition") => Some("set_stack_transition"),
                    _ => None,
                };
                if let Some(setter) = setter {
                    let reactive = authored.binding == Binding::Reactive;
                    let value = match (setter, page_value) {
                        ("set_page" | "set_stack_path", Some(value)) => value.clone(),
                        _ => {
                            let expr = if reactive {
                                self.reactive_expr(authored.value)
                            } else {
                                authored.value.clone()
                            };
                            self.expr(&expr, None)
                        }
                    };
                    if let Some(call) = self.erased_call(setter, entity, Some(value), route, at) {
                        props.push(UiProp {
                            span: at,
                            apply: PropApply::Call(
                                mirui_schema::prop::PropertyEffectRole::Maintenance,
                            ),
                            value: call,
                            reactive,
                            layout: Vec::new(),
                        });
                    }
                    continue;
                }
            }
            // Fields of a module-local `#[component]` custom widget: static
            // fields were already written into the attached struct; reactive
            // fields update the component in place.
            if let Some(comp_id) = local_comp {
                if matches!(authored.class, Class::Field | Class::BoundField)
                    && let ItemNode::Struct(s) = &self.cx.def(comp_id).node
                    && !s.fields.iter().any(|field| {
                        field.ident.as_ref().is_some_and(|id| *id == authored.name)
                            && crate::component::is_input(field)
                    })
                {
                    self.error(
                        codes::UNSUPPORTED_ITEM,
                        at,
                        format!("`{name}` has no declared input `{}`", authored.name),
                    );
                    continue;
                }
                match &authored.class {
                    Class::Field => continue,
                    Class::BoundField => {
                        if constraints
                            .as_ref()
                            .is_some_and(|members| members.iter().any(|m| m.name == authored.name))
                        {
                            continue;
                        }
                        if let Some(update) = self.local_component_bound_field(
                            comp_id,
                            entity,
                            &authored.name,
                            authored.value,
                            at,
                        ) {
                            props.push(UiProp {
                                span: at,
                                apply: PropApply::Call(
                                    mirui_schema::prop::PropertyEffectRole::Display,
                                ),
                                value: update,
                                reactive: true,
                                layout: Vec::new(),
                            });
                        }
                        continue;
                    }
                    _ => {}
                }
            }
            match &authored.class {
                Class::ResponsivePreset(layout) => {
                    let Some(((value, kind), deps)) = self.layout_eval(layout, at, |this, body| {
                        let outer = std::mem::replace(&mut this.in_style_binding, true);
                        let res = this.preset_kind(body, w);
                        this.in_style_binding = outer;
                        Some(res)
                    }) else {
                        continue;
                    };
                    let explicit = proc_macro2::Literal::u64_suffixed(plan.explicit_mask());
                    if let Some(call) = self.native_step(
                        &format!("ui::style::apply_responsive_style_{kind}"),
                        vec![
                            StepArg::Widget,
                            StepArg::Lowered(value),
                            StepArg::Value(Box::new(syn::parse_quote!(#explicit))),
                        ],
                        &[parent, entity],
                        at,
                    ) {
                        props.push(UiProp {
                            span: at,
                            apply: PropApply::ResponsiveCall,
                            value: call,
                            reactive: false,
                            layout: deps,
                        });
                    }
                    continue;
                }
                Class::ResponsiveClasses(layout) => {
                    let Some((value, deps)) = self.layout_eval(layout, at, |this, body| {
                        let value = match static_class_names(body) {
                            Some(names) => this.expr(&names, None),
                            None => this.expr(body, None),
                        };
                        Some(value)
                    }) else {
                        continue;
                    };
                    let found = self.shallow(&value.ty);
                    let call = if matches!(&found, Ty::Ref(_, inner) if **inner == Ty::Str) {
                        self.native_step(
                            "ui::style::replace_class_str_changed",
                            vec![StepArg::Widget, StepArg::Typed(value)],
                            &[parent, entity],
                            at,
                        )
                    } else {
                        self.native_step(
                            "ui::style::replace_classes_changed",
                            vec![StepArg::Widget, StepArg::Lowered(value)],
                            &[parent, entity],
                            at,
                        )
                    };
                    if let Some(call) = call {
                        props.push(UiProp {
                            span: at,
                            apply: PropApply::ResponsiveCall,
                            value: call,
                            reactive: false,
                            layout: deps,
                        });
                    }
                    continue;
                }
                _ => {}
            }
            let (reactive, prop) = match &authored.class {
                Class::Property(_) => (false, authored.name.as_str()),
                // The text binding.
                Class::Bound(p) if p.rust_name == "TextContent" => continue,
                Class::Bound(_) => (true, authored.name.as_str()),
                // A `$` field of a described widget, through the prop its
                // description gives the field.
                Class::BoundField => (true, authored.name.as_str()),
                // A static field of a described widget, written once.
                Class::Field if described_widget(w) => (false, authored.name.as_str()),
                Class::Transform(t) => (authored.binding == Binding::Reactive, t.prop_name()),
                Class::Responsive(..) => (false, authored.name.as_str()),
                // Part of the build.
                _ => continue,
            };
            let catalog = self.cx.catalog;
            let Some((entry, item)) = owner
                .native()
                .and_then(|(ns, widget)| catalog.find_prop(ns, widget.name, prop))
                .or_else(|| {
                    if matches!(authored.class, Class::Field | Class::BoundField) {
                        return None;
                    }
                    catalog
                        .find_callable(
                            FRAMEWORK,
                            &mut |c| matches!(c, CallableRef::CommonPropApply(p) if p.name == prop),
                        )
                        .and_then(|e| match e.item {
                            CallableRef::CommonPropApply(p) => {
                                Some(mirui_schema::api::CatalogEntry {
                                    namespace: e.namespace,
                                    id: e.id,
                                    item: p,
                                })
                            }
                            _ => None,
                        })
                })
                .and_then(|e| Some((e, catalog.callable(e.namespace, e.id?)?)))
            else {
                self.error(
                    codes::UNRESOLVED_NAME,
                    at,
                    if let Some((ns, d)) = owner.native().filter(|(ns, _)| *ns != FRAMEWORK) {
                        format!("widget `{ns}::{}` has no prop `{prop}`", d.name)
                    } else {
                        format!("widget `{name}` has no prop `{prop}`")
                    },
                );
                continue;
            };
            let ty = self.cx.ty_from_ref(&entry.item.ty, at);
            let (value, layout) = match &authored.class {
                Class::Responsive(_, layout) => {
                    if !entry.item.responsive {
                        self.error(
                            codes::UNSUPPORTED_EXPR,
                            at,
                            format!("`{prop}` of `{name}` does not take a responsive `@` value"),
                        );
                        continue;
                    }
                    let Some((value, deps)) = self.layout_value(layout, &ty, at) else {
                        continue;
                    };
                    (value, deps)
                }
                // Written as the native expansion writes the field,
                // `field = value.into()`: an unsuffixed literal takes the
                // type rustc gives it there.
                Class::Field => {
                    let value = authored.value;
                    let into: syn::Expr = syn::parse_quote!((#value).into());
                    let e = self.expr(&into, Some(&ty));
                    (self.coerce(e, &ty), Vec::new())
                }
                _ => {
                    let expr = if reactive {
                        self.reactive_expr(authored.value)
                    } else {
                        authored.value.clone()
                    };
                    (self.ui_value(&expr, &ty), Vec::new())
                }
            };
            props.push(UiProp {
                span: at,
                apply: PropApply::Prop(NativeRef {
                    namespace: entry.namespace,
                    id: entry.id.expect("callable has an id"),
                    item,
                }),
                value,
                reactive,
                layout,
            });
        }
        let lookups = std::mem::replace(&mut self.id_lookups, false);
        let events = w
            .events
            .iter()
            .filter(|e| !is_create_page_event(e) && create_cell(e).is_none())
            .filter_map(|e| self.ui_event(e, owner))
            .collect();
        let pages = match (&route, w.events.iter().find(|e| is_create_page_event(e))) {
            (Some((route, _)), Some(e)) => {
                let span = self.span(&e.name);
                if let Some(c) = create_page(e) {
                    self.page_build(c, route, span).map(Box::new)
                } else {
                    self.page_build_named(e, route, span).map(Box::new)
                }
            }
            (None, Some(_)) => {
                self.error(
                    codes::UNSUPPORTED_ITEM,
                    span,
                    format!("`on CreatePage` is not supported on `{name}`"),
                );
                None
            }
            _ => match w
                .events
                .iter()
                .find_map(|e| create_cell(e).map(|c| (c, self.span(&e.name))))
            {
                Some((c, at)) if cell_widget(&name) => self.cell_build(c, &name, at).map(Box::new),
                Some(_) => {
                    self.error(
                        codes::UNSUPPORTED_ITEM,
                        span,
                        format!("`on CreateCell` is not supported on `{name}`"),
                    );
                    None
                }
                None => None,
            },
        };
        self.id_lookups = lookups;
        self.parent_reserves = Some(Vec::new());
        let children = self.ui_nodes(&w.children);
        build.extend(self.parent_reserves.take().unwrap_or_default());
        let bundle_image_src = (w.widget_id == Some(mirui_schema::widget::WidgetId::Image))
            .then(|| {
                plan.authored()
                    .find(|(a, _)| a.name == "src" && a.binding == Binding::Static)
                    .and_then(|(a, _)| match a.value {
                        syn::Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Str(s),
                            ..
                        }) => Some(s.value()),
                        _ => None,
                    })
            })
            .flatten();
        Some(WidgetNode {
            literal_id: literal_id(w).map(|s| (s.value(), self.span(s))),
            name,
            parent,
            entity,
            build,
            components,
            class_bind,
            style_bind,
            text_bind,
            props,
            events,
            pages,
            bundle_image_src,
            children,
            span,
        })
    }

    /// The route type of page widget `w`, from the annotation of its
    /// `CreatePage` closure or its `page:` / `path:` value, with that value
    /// lowered as an `Option` (`Option<R>` for `PageView`,
    /// `Option<model!(NavigationPath<R>)>` for `NavigationStack`).
    fn page_route(
        &mut self,
        w: &WidgetNodeIr,
        plan: &WidgetPlan<'_>,
        span: Span,
    ) -> Option<(Ty, Option<Expr>)> {
        let is_stack = w.name == "NavigationStack";
        let attr_name = if is_stack { "path" } else { "page" };
        let attr = plan
            .authored()
            .map(|(a, _)| a)
            .find(|a| a.name == attr_name);
        let annotated = match page_route(w) {
            Some(PageRoute::Annotated(ty)) => Some(self.lower_ty(&ty)),
            Some(PageRoute::Page(_) | PageRoute::Path(_)) => None,
            None => self.named_create_page_route(w),
        };
        if annotated.is_none() && attr.is_none() {
            return None;
        }
        let Some(attr) = attr else {
            return annotated.map(|ty| (ty, None));
        };
        let attr_expr = if attr.binding == Binding::Reactive {
            self.reactive_expr(attr.value)
        } else {
            attr.value.clone()
        };
        let value = self.expr(&attr_expr, None);
        let found = self.shallow(&value.ty);
        if is_stack {
            let (model_ty, value) = match found {
                Ty::Option(inner) => ((*inner).clone(), value),
                other => {
                    let v = self.fresh_ident("path");
                    let some: syn::Expr = syn::parse_quote!(Some(#v));
                    let ty = Ty::Option(Box::new(other.clone()));
                    let at = value.span;
                    (
                        other,
                        self.with_bindings(vec![(v, value, false)], &some, Some(&ty), at),
                    )
                }
            };
            let route = match self.shallow(&model_ty) {
                Ty::Model(m)
                    if !m.prepared && m.desc.name == "NavigationPath" && m.args.len() == 1 =>
                {
                    m.args[0].clone()
                }
                Ty::Error => return annotated.map(|ty| (ty, None)),
                other => {
                    let shown = self.show(&other);
                    self.error(
                        codes::TYPE_MISMATCH,
                        value.span,
                        format!(
                            "`NavigationStack` `path:` expects a `NavigationPath<R>` handle or `Option`, found `{shown}`"
                        ),
                    );
                    return None;
                }
            };
            if let Some(ty) = annotated {
                self.vars.unify(&route, &ty);
                return Some((ty, Some(value)));
            }
            return Some((route, Some(value)));
        }
        let (route, value) = match found {
            Ty::Option(inner) => ((*inner).clone(), value),
            route => {
                let v = self.fresh_ident("page");
                let some: syn::Expr = syn::parse_quote!(Some(#v));
                let ty = Ty::Option(Box::new(route.clone()));
                let at = value.span;
                (
                    route,
                    self.with_bindings(vec![(v, value, false)], &some, Some(&ty), at),
                )
            }
        };
        let route = match annotated {
            Some(ty) => {
                let want = Ty::Option(Box::new(ty.clone()));
                let value = self.coerce(value, &want);
                return Some((ty, Some(value)));
            }
            None => route,
        };
        let _ = span;
        Some((route, Some(value)))
    }

    /// `name::<route>(widget, value)` (or `name::<route>(widget)`), a
    /// described erased step of a page widget.
    fn erased_call(
        &mut self,
        name: &str,
        entity: LocalId,
        value: Option<Expr>,
        route: &Ty,
        span: Span,
    ) -> Option<Expr> {
        let catalog = self.cx.catalog;
        let path = format!("ui::widgets::{name}");
        let Some((namespace, id, item)) = catalog
            .find_fn(FRAMEWORK, &path)
            .and_then(|e| Some((e.namespace, e.id?, e.item)))
        else {
            self.error(
                codes::UNRESOLVED_NAME,
                span,
                format!("`{path}` is missing from the API catalog"),
            );
            return None;
        };
        self.scopes.push(Vec::new());
        self.bind_name("__mirui_page_widget", entity);
        let mut stmts = Vec::new();
        let mut args: Vec<syn::Expr> = vec![syn::parse_quote!(__mirui_page_widget)];
        if let Some(value) = value {
            let v = self.new_local("__mirui_page_value", value.ty.clone(), false, span);
            stmts.push(let_local(v, value, span));
            self.bind_name("__mirui_page_value", v);
            args.push(syn::parse_quote!(__mirui_page_value));
        }
        let args: Vec<&syn::Expr> = args.iter().collect();
        let call = self.native_call_with(
            namespace,
            id,
            item,
            None,
            &args,
            Some(vec![route.clone()]),
            span,
        );
        self.scopes.pop();
        Some(mk(
            ExprKind::Block(Block {
                stmts,
                tail: Some(Box::new(call)),
            }),
            Ty::Unit,
            span,
        ))
    }

    /// The pages of `on CreatePage(|ev| ui!(..))`: optional leading `let`
    /// statements and the tree, with `ev.route()` read as a borrow of the
    /// route local.
    fn page_build(&mut self, c: &syn::ExprClosure, route: &Ty, span: Span) -> Option<PageBuild> {
        let Some((param, lets, tokens)) = page_closure(c) else {
            self.push_diag(
                Diagnostic::error(
                    codes::UNSUPPORTED_EXPR,
                    span,
                    "a `CreatePage` handler body is `let` statements and one `ui!`",
                )
                .help(
                    "move statements that are not `let` bindings into an event handler or system",
                ),
            );
            return None;
        };
        let (lets, parts) = match &param {
            Some((param, _)) => {
                let lets = lets
                    .into_iter()
                    .map(|s| {
                        let rewritten = route_reads(quote::quote!(#s), param);
                        syn::parse2::<syn::Block>(quote::quote!({ #rewritten }))
                            .ok()
                            .and_then(|b| b.stmts.into_iter().next())
                            .unwrap_or(s)
                    })
                    .collect();
                let parts = tokens.into_iter().map(|t| route_reads(t, param)).collect();
                (lets, parts)
            }
            None => (lets, tokens),
        };
        let tree = match crate::ui::parse_ui_parts(&parts) {
            Ok(tree) => tree,
            Err(e) => {
                self.error(codes::MACRO_EXPANSION, span, e.to_string());
                return None;
            }
        };
        self.scopes.push(Vec::new());
        let local = self.new_local("__mirui_route", route.clone(), false, span);
        self.bind_name("__mirui_route", local);
        let binds = if lets.is_empty() {
            None
        } else {
            let mut stmts = Vec::with_capacity(lets.len());
            for stmt in &lets {
                if let syn::Stmt::Local(l) = stmt {
                    stmts.push(self.let_stmt(l));
                }
            }
            Some(mk(
                ExprKind::Block(Block { stmts, tail: None }),
                Ty::Unit,
                span,
            ))
        };
        let nodes = self.ui_nodes(&tree.nodes);
        self.scopes.pop();
        Some(PageBuild {
            span,
            kind: ConstructionKind::CreatePage,
            route: local,
            binds,
            nodes,
        })
    }

    /// Resolve the route type `R` from a named `on CreatePage(handler::callback(..))`
    /// whose `#[event]` handler takes `event!(CreatePage<R>)`.
    fn named_create_page_route(&mut self, w: &WidgetNodeIr) -> Option<Ty> {
        let e = w.events.iter().find(|e| is_create_page_event(e))?;
        let path = handler_path(&e.callback)?;
        let segs = crate::resolve_names::path_segments(&path);
        let pr =
            self.cx
                .res
                .resolve_segments(self.module, &segs, crate::resolve_names::Ns::Value)?;
        if pr.consumed != segs.len() {
            return None;
        }
        let Res::Def(def_id) = pr.res else {
            return None;
        };
        let func = self.cx.krate.page_handlers.get(&def_id)?.clone();
        let def = self.cx.def(def_id);
        for input in &func.sig.inputs {
            let syn::FnArg::Typed(pt) = input else {
                continue;
            };
            let Ok(ComposeParamKind::Event(syn::Type::Path(tp))) = parse_role_type(&pt.ty) else {
                continue;
            };
            let last = tp.path.segments.last()?;
            if last.ident != "CreatePage" {
                continue;
            }
            let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
                continue;
            };
            let Some(syn::GenericArgument::Type(route_ty)) = args.args.first() else {
                continue;
            };
            return Some(self.cx.lower_ty(def.module, None, route_ty, def.file, None));
        }
        None
    }

    /// The pages of `on CreatePage(handler::callback(args..))`: resolves the
    /// named `#[event]` handler, binds its call-site arguments, and lowers its
    /// `ui!` body with `event.route()` rewritten to the route local.
    fn page_build_named(
        &mut self,
        e: &EventHandlerIr,
        route: &Ty,
        span: Span,
    ) -> Option<PageBuild> {
        let (syn::Expr::Call(call), Some(path)) = (&e.callback, handler_path(&e.callback)) else {
            let at = self.span(&e.callback);
            self.error(
                codes::UNSUPPORTED_EXPR,
                at,
                "a `CreatePage` handler must be an inline closure or `handler::callback(..)`",
            );
            return None;
        };
        let at = self.span(&call.func);
        let segs = crate::resolve_names::path_segments(&path);
        let Some(pr) = self
            .cx
            .res
            .resolve_segments(self.module, &segs, crate::resolve_names::Ns::Value)
            .filter(|pr| pr.consumed == segs.len())
        else {
            self.cx.res.report_unresolved(
                &mut self.cx.diags,
                at,
                &segs.join("::"),
                crate::resolve_names::Ns::Value,
            );
            return None;
        };
        let Res::Def(def_id) = pr.res else {
            self.error(
                codes::UNRESOLVED_NAME,
                at,
                format!("`{}` is not a `CreatePage` `#[event]` fn", segs.join("::")),
            );
            return None;
        };
        let Some(func) = self.cx.krate.page_handlers.get(&def_id).cloned() else {
            self.error(
                codes::UNRESOLVED_NAME,
                at,
                format!("`{}` is not a `CreatePage` `#[event]` fn", segs.join("::")),
            );
            return None;
        };
        let handler_def = self.cx.def(def_id);
        let handler_module = handler_def.module;
        let handler_file = handler_def.file;

        let mut event_param: Option<syn::Ident> = None;
        let mut extra_params: Vec<(String, Ty)> = Vec::new();
        for input in &func.sig.inputs {
            let syn::FnArg::Typed(pt) = input else {
                continue;
            };
            let syn::Pat::Ident(pi) = pt.pat.as_ref() else {
                continue;
            };
            let pname = pi.ident.unraw().to_string();
            match parse_role_type(&pt.ty) {
                Ok(ComposeParamKind::Event(_)) => {
                    event_param = Some(pi.ident.clone());
                }
                Ok(ComposeParamKind::ModelRead(ty)) => {
                    let mut lowered =
                        self.cx
                            .lower_ty(handler_module, None, &ty, handler_file, None);
                    if let Ty::Model(ref mut m) = lowered {
                        m.prepared = false;
                    } else if self.cx.is_model_ty(&lowered) {
                        lowered = Ty::Ref(false, Box::new(lowered));
                    }
                    extra_params.push((pname, lowered));
                }
                Ok(ComposeParamKind::Plain(ty) | ComposeParamKind::Prop(ty)) => {
                    let lowered = self
                        .cx
                        .lower_ty(handler_module, None, &ty, handler_file, None);
                    extra_params.push((pname, lowered));
                }
                _ => {}
            }
        }
        if call.args.len() != extra_params.len() {
            self.error(
                codes::WRONG_ARG_COUNT,
                at,
                format!(
                    "`{}::callback` takes {} argument(s) but {} were supplied",
                    segs.join("::"),
                    extra_params.len(),
                    call.args.len()
                ),
            );
            return None;
        }
        // Evaluate call-site arguments in the caller's module & scope.
        let mut arg_bindings: Vec<(String, LocalId, Stmt)> = Vec::new();
        for (arg, (pname, pty)) in call.args.iter().zip(&extra_params) {
            let value = match crate::hir::compose::model_arg(arg) {
                Some(model) if matches!(pty, Ty::Ref(..)) => {
                    let expr_str = match pty {
                        Ty::Ref(_, inner) if matches!(**inner, Ty::Ref(..) | Ty::Model(_)) => {
                            format!("&{model}")
                        }
                        _ => model,
                    };
                    let expr: syn::Expr = syn::parse_str(&expr_str).expect("identifier");
                    self.expr(&expr, Some(pty))
                }
                _ => self.expr(arg, Some(pty)),
            };
            let value = self.coerce(value, pty);
            let local = self.new_local(pname, pty.clone(), false, span);
            let stmt = let_local(local, value, span);
            arg_bindings.push((pname.clone(), local, stmt));
        }

        let Some((ui_start, tokens)) = crate::hir::compose::ui_body_split(&func.block) else {
            self.push_diag(
                Diagnostic::error(
                    codes::UNSUPPORTED_EXPR,
                    span,
                    "a `CreatePage` handler body is `let` statements and one `ui!`",
                )
                .help(
                    "move statements that are not `let` bindings into an event handler or system",
                ),
            );
            return None;
        };
        let lets: Vec<syn::Stmt> = func.block.stmts[..ui_start]
            .iter()
            .filter(|s| matches!(s, syn::Stmt::Local(_)))
            .cloned()
            .collect();
        let (lets, parts) = match &event_param {
            Some(param) => {
                let lets = lets
                    .into_iter()
                    .map(|s| {
                        let rewritten = route_reads(quote::quote!(#s), param);
                        syn::parse2::<syn::Block>(quote::quote!({ #rewritten }))
                            .ok()
                            .and_then(|b| b.stmts.into_iter().next())
                            .unwrap_or(s)
                    })
                    .collect();
                let parts = tokens.into_iter().map(|t| route_reads(t, param)).collect();
                (lets, parts)
            }
            None => (lets, tokens),
        };
        let tree = match crate::ui::parse_ui_parts(&parts) {
            Ok(tree) => tree,
            Err(e) => {
                self.error(codes::MACRO_EXPANSION, span, e.to_string());
                return None;
            }
        };

        let outer_module = std::mem::replace(&mut self.module, handler_module);
        let outer_file = std::mem::replace(&mut self.file, handler_file);
        self.scopes.push(Vec::new());
        let local = self.new_local("__mirui_route", route.clone(), false, span);
        self.bind_name("__mirui_route", local);
        let mut stmts = Vec::with_capacity(arg_bindings.len() + lets.len());
        for (pname, arg_local, stmt) in arg_bindings {
            stmts.push(stmt);
            self.bind_name(&pname, arg_local);
        }
        for stmt in &lets {
            if let syn::Stmt::Local(l) = stmt {
                stmts.push(self.let_stmt(l));
            }
        }
        let binds = (!stmts.is_empty())
            .then(|| mk(ExprKind::Block(Block { stmts, tail: None }), Ty::Unit, span));
        let nodes = self.ui_nodes(&tree.nodes);
        self.scopes.pop();
        self.module = outer_module;
        self.file = outer_file;
        Some(PageBuild {
            span,
            kind: ConstructionKind::CreatePage,
            route: local,
            binds,
            nodes,
        })
    }

    /// The cell tree of `on CreateCell(|ev| ui!(..))`: optional leading `let`
    /// statements and the tree, with `ev` bound to the described `CreateCell`
    /// event carrying the live `ListItem` handle.
    fn cell_build(&mut self, c: &syn::ExprClosure, widget: &str, span: Span) -> Option<PageBuild> {
        let Some((param, lets, tokens)) = cell_closure(c) else {
            self.push_diag(
                Diagnostic::error(
                    codes::UNSUPPORTED_EXPR,
                    span,
                    "a `CreateCell` handler body is `let` statements and one `ui!`",
                )
                .help(
                    "move statements that are not `let` bindings into an event handler or system",
                ),
            );
            return None;
        };
        let catalog = self.cx.catalog;
        let bind_entry = catalog.find_callable(FRAMEWORK, &mut |c| {
            matches!(
                c,
                CallableRef::EventBind(e)
                    if e.name == "CreateCell"
                        && e.route == RouteKind::WidgetConstruction
                        && matches!(e.source, mirui_schema::api::EventSourceDesc::Widget(w) if w == widget)
            )
        });
        let payload_entry = catalog.find_callable(FRAMEWORK, &mut |c| {
            matches!(
                c,
                CallableRef::EventPayload(e)
                    if e.name == "CreateCell"
                        && e.route == RouteKind::WidgetConstruction
                        && matches!(e.source, mirui_schema::api::EventSourceDesc::Widget(w) if w == widget)
            )
        });
        let (Some(bind_entry), Some(payload_entry)) = (bind_entry, payload_entry) else {
            self.error(
                codes::UNKNOWN_EXTERN,
                span,
                format!("`{widget}::CreateCell` is missing from the API catalog"),
            );
            return None;
        };
        let CallableRef::EventPayload(event_desc) = payload_entry.item else {
            unreachable!("EventPayload entry")
        };
        let payload_ty = self.cx.ty_from_ref(&event_desc.payload, span);
        let tree = match crate::ui::parse_ui_parts(&tokens) {
            Ok(tree) => tree,
            Err(e) => {
                self.error(codes::MACRO_EXPANSION, span, e.to_string());
                return None;
            }
        };
        self.scopes.push(Vec::new());
        let local_name = param.as_ref().map_or_else(
            || "__mirui_cell_event".to_string(),
            |i| i.unraw().to_string(),
        );
        let local = self.new_local(&local_name, payload_ty, false, span);
        if param.is_some() {
            self.bind_name(&local_name, local);
        }
        let binds = if lets.is_empty() {
            None
        } else {
            let mut stmts = Vec::with_capacity(lets.len());
            for stmt in &lets {
                if let syn::Stmt::Local(l) = stmt {
                    stmts.push(self.let_stmt(l));
                }
            }
            Some(mk(
                ExprKind::Block(Block { stmts, tail: None }),
                Ty::Unit,
                span,
            ))
        };
        let nodes = self.ui_nodes(&tree.nodes);
        self.scopes.pop();
        Some(PageBuild {
            span,
            kind: ConstructionKind::Described {
                bind: NativeRef {
                    namespace: bind_entry.namespace,
                    id: bind_entry.id.expect("callable has an id"),
                    item: bind_entry.item,
                },
                payload: NativeRef {
                    namespace: payload_entry.namespace,
                    id: payload_entry.id.expect("callable has an id"),
                    item: payload_entry.item,
                },
            },
            route: local,
            binds,
            nodes,
        })
    }

    /// The described native calls that build widget `w` from its resolved
    /// `plan`, each the call the native expansion makes for the same entry
    /// with the value it passes: the builder steps in source order (a
    /// static `border_color` last, with the width it implies), the layout
    /// of the layout fields, the construction defaults, the component
    /// inserts, then attaching the widget to `parent`.
    #[allow(clippy::too_many_arguments)]
    fn ui_build(
        &mut self,
        w: &WidgetNodeIr,
        plan: &WidgetPlan<'_>,
        parent: LocalId,
        entity: LocalId,
        route: Option<&Ty>,
        owner: WidgetOwner,
        components: &mut Vec<(DefId, Expr)>,
        span: Span,
    ) -> Vec<Expr> {
        use crate::style_expand::StyleFieldCodegen as _;
        use quote::{format_ident, quote};

        let mut steps = Vec::new();
        let mut layout_preludes = Vec::new();
        let mut layout_fields = Vec::new();
        let mut border_color = None;
        let mut implied_border_width = None;
        let mut construction = Vec::new();
        for entry in &plan.entries {
            match &entry.kind {
                Kind::Authored(a) => match &a.class {
                    Class::Style(spec) => match spec.target {
                        StyleTarget::Layout => {
                            let key = format_ident!("{}", spec.key);
                            let value = if spec.id == StyleFieldId::Padding {
                                crate::style_expand::padding(a.value)
                                    .expect("the typed `#[compose]` predicate checks `padding`")
                            } else {
                                spec.layout_value(a.value, false)
                            };
                            layout_fields.push(quote! { #key: #value });
                        }
                        StyleTarget::Common if spec.id == StyleFieldId::BorderColor => {
                            border_color = Some((a.value, entry.span));
                        }
                        StyleTarget::Common => {
                            steps.push((a.name.clone(), vec![StepArg::Into(a.value)], entry.span));
                        }
                        // Written over the `Button` before it is inserted.
                        StyleTarget::Button => {}
                        StyleTarget::Text => {
                            unreachable!("the typed `#[compose]` predicate admits these targets")
                        }
                    },
                    Class::Frame {
                        shared: false,
                        width,
                        height,
                    } => {
                        let w = crate::style_expand::dimension_runtime(width);
                        let h = crate::style_expand::dimension_runtime(height);
                        layout_fields.push(quote! { width: #w });
                        layout_fields.push(quote! { height: #h });
                    }
                    Class::Frame { width, .. } => {
                        let dim = crate::style_expand::dimension_runtime(width);
                        layout_preludes.push(quote! {
                            let __mirui_frame = #dim;
                        });
                        layout_fields.push(quote! { width: __mirui_frame });
                        layout_fields.push(quote! { height: __mirui_frame });
                    }
                    Class::Inset {
                        shared: false,
                        horizontal,
                        vertical,
                    } => {
                        let h = crate::style_expand::dimension_runtime(horizontal);
                        let v = crate::style_expand::dimension_runtime(vertical);
                        layout_preludes.push(quote! {
                            let __mirui_inset_h = #h;
                            let __mirui_inset_v = #v;
                        });
                        layout_fields.push(quote! { left: __mirui_inset_h });
                        layout_fields.push(quote! { right: __mirui_inset_h });
                        layout_fields.push(quote! { top: __mirui_inset_v });
                        layout_fields.push(quote! { bottom: __mirui_inset_v });
                    }
                    Class::Inset { horizontal, .. } => {
                        let dim = crate::style_expand::dimension_runtime(horizontal);
                        layout_preludes.push(quote! {
                            let __mirui_inset = #dim;
                        });
                        layout_fields.push(quote! { left: __mirui_inset });
                        layout_fields.push(quote! { right: __mirui_inset });
                        layout_fields.push(quote! { top: __mirui_inset });
                        layout_fields.push(quote! { bottom: __mirui_inset });
                    }
                    Class::AspectRatio => {
                        steps.push((
                            "aspect_ratio".to_string(),
                            vec![StepArg::Into(a.value)],
                            entry.span,
                        ));
                    }
                    Class::GridColumns => {
                        steps.push((
                            "columns".to_string(),
                            vec![StepArg::Into(a.value)],
                            entry.span,
                        ));
                    }
                    Class::GridRowHeight => {
                        let dim = crate::style_expand::dimension_runtime(a.value);
                        steps.push((
                            "row_height".to_string(),
                            vec![StepArg::Value(Box::new(syn::parse_quote!(#dim)))],
                            entry.span,
                        ));
                    }
                    Class::ColSpan => {
                        steps.push((
                            "col_span".to_string(),
                            vec![StepArg::Value(Box::new(a.value.clone()))],
                            entry.span,
                        ));
                    }
                    Class::Gap => {
                        for spec in mirui_schema::style::fields_by_name(&a.name) {
                            let key = format_ident!("{}", spec.key);
                            let value = spec.layout_value(a.value, false);
                            layout_fields.push(quote! { #key: #value });
                        }
                    }
                    Class::Border { color, width } => steps.push((
                        "border".to_string(),
                        vec![StepArg::Into(color), StepArg::Into(width)],
                        entry.span,
                    )),
                    Class::OutlineShorthand { color, width } => steps.push((
                        "outline".to_string(),
                        vec![StepArg::Into(color), StepArg::Into(width)],
                        entry.span,
                    )),
                    Class::Outline(attr) => {
                        let method = match attr {
                            crate::resolve::OutlineAttr::Color => "outline_color",
                            crate::resolve::OutlineAttr::Width => "outline_width",
                        };
                        steps.push((method.to_string(), vec![StepArg::Into(a.value)], entry.span));
                    }
                    // `.text_path(..)` of the native builder.
                    Class::TextPath => {
                        steps.push((
                            "text_path".to_string(),
                            vec![StepArg::Into(a.value)],
                            entry.span,
                        ));
                    }
                    // Applied after the build.
                    _ => {}
                },
                Kind::Inferred(Inferred::AbsolutePosition) => {
                    layout_fields.push(quote! { position: ::mirui::ui::layout::Position::Absolute })
                }
                Kind::Inferred(Inferred::BorderWidth { px }) => implied_border_width = Some(*px),
                Kind::Default(default) => match *default {
                    WidgetDefault::ScrollContainer => {
                        construction.push(("init_scroll_container", vec![StepArg::Widget]));
                    }
                    WidgetDefault::GridContainer => {
                        construction.push(("init_grid_container", vec![StepArg::Widget]));
                    }
                },
            }
        }
        let width: syn::Expr;
        if let Some((color, at)) = border_color {
            let (method, args) = match implied_border_width {
                Some(px) => {
                    let px = proc_macro2::Literal::i32_unsuffixed(px);
                    width = syn::parse_quote!(#px);
                    (
                        "border".to_string(),
                        vec![StepArg::Into(color), StepArg::Into(&width)],
                    )
                }
                None => ("border_color".to_string(), vec![StepArg::Into(color)]),
            };
            steps.push((method, args, at));
        }

        let mut out = Vec::new();
        let entity_ty = self.locals[entity.0 as usize].ty.clone();
        for key in std::mem::take(&mut self.reserve_now) {
            out.extend(self.reserve_step(&key, span));
        }
        let reserved = self.reserved_widget.take();
        let spawn = match &reserved {
            Some(key) => self.find_by_id(key, span),
            None => self.native_step("__macro_support::widget::spawn", vec![], &[], span),
        };
        if let Some(spawn) = spawn {
            let place = mk(ExprKind::Local(entity), entity_ty, span);
            out.push(mk(
                ExprKind::Assign(Box::new(place), Box::new(spawn)),
                Ty::Unit,
                span,
            ));
        }
        if reserved.is_some() {
            out.extend(self.native_step(
                "__macro_support::widget::build_reserved",
                vec![StepArg::Widget],
                &[parent, entity],
                span,
            ));
        }
        for (method, args, at) in steps {
            let span = Span::of(self.file, at);
            let path = format!("__macro_support::widget::{method}");
            let args: Vec<_> = std::iter::once(StepArg::Widget).chain(args).collect();
            out.extend(self.native_step(&path, args, &[parent, entity], span));
        }
        if !layout_fields.is_empty() {
            let layout: syn::Expr = syn::parse_quote!({
                #(#layout_preludes)*
                ::mirui::ui::layout::LayoutStyle { #(#layout_fields,)* ..Default::default() }
            });
            out.extend(self.native_step(
                "__macro_support::widget::layout",
                vec![StepArg::Widget, StepArg::Value(Box::new(layout))],
                &[parent, entity],
                span,
            ));
        }
        out.extend(self.text_insert(w, plan, parent, entity, span));
        if let Some(comp_id) = owner.local() {
            if let Some(val) = self.local_component_widget_value(w, plan, comp_id, span) {
                components.push((comp_id, val));
            }
        } else {
            out.extend(self.component_insert(w, owner, plan, entity, span));
        }
        // A `PageView` / `NavigationStack` component, for its route type.
        if let Some(route) = route {
            let insert = if w.name == "NavigationStack" {
                "insert_navigation_stack"
            } else {
                "insert_page_view"
            };
            out.extend(self.erased_call(insert, entity, None, route, span));
        }
        // Its `enter:` / `exit:` presence and `animate:` transitions, as
        // the native expansion installs them before applying its style.
        if let Some(presence) =
            crate::style_expand::presence_array(w.enter.as_ref(), w.exit.as_ref())
        {
            out.extend(self.native_step(
                "ui::style::install_ui_presence",
                vec![
                    StepArg::Widget,
                    StepArg::Value(Box::new(syn::parse_quote!(&#presence))),
                ],
                &[parent, entity],
                span,
            ));
        }
        if !w.transitions.is_empty() {
            let (builtin, custom): (Vec<_>, Vec<_>) = w
                .transitions
                .iter()
                .cloned()
                .partition(|t| !t.slots.is_empty());
            if !builtin.is_empty() {
                let transitions = crate::style_expand::transition_array(&builtin)
                    .expect("built-in animation slots");
                out.extend(self.native_step(
                    "ui::style::install_ui_transitions",
                    vec![
                        StepArg::Widget,
                        StepArg::Value(Box::new(syn::parse_quote!(&#transitions))),
                    ],
                    &[parent, entity],
                    span,
                ));
            }
            for entry in &custom {
                let key = entry.key.to_string();
                let has_bound = plan
                    .authored()
                    .any(|(a, _)| a.name == key && matches!(a.class, Class::BoundField));
                if !has_bound {
                    let at = self.span(&entry.key);
                    self.error(
                        codes::MACRO_EXPANSION,
                        at,
                        format!(
                            "animation key `{key}` requires a reactive field binding `{key}: ${{ ... }}` on this component"
                        ),
                    );
                    continue;
                }
                let key_lit = syn::LitStr::new(&key, entry.key.span());
                out.extend(self.native_step(
                    "ui::style::install_field_transition",
                    vec![
                        StepArg::Widget,
                        StepArg::Value(Box::new(syn::parse_quote!(#key_lit))),
                        StepArg::Into(&entry.value),
                    ],
                    &[parent, entity],
                    span,
                ));
            }
        }
        // Its `[..]` list, which the native expansion inserts before
        // applying its style: a described component through its attach
        // callable, a `#[component]` struct of the module where the
        // blueprint attaches it.
        for value in &w.enchants {
            let value = self.expr(value, None);
            let ty = self.shallow(&value.ty);
            let primary = match &ty {
                Ty::Adt(id) => Some(*id) == owner.local(),
                Ty::Extern(x) => owner
                    .native()
                    .is_some_and(|(ns, w)| ns == x.namespace && w.name == x.desc.name),
                _ => false,
            };
            if primary {
                self.error(
                    codes::UNSUPPORTED_ITEM,
                    value.span,
                    format!("duplicate primary component on `{}`", w.name),
                );
                continue;
            }
            match ty {
                Ty::Adt(id) if self.cx.def(id).attrs.component => components.push((id, value)),
                Ty::Extern(x)
                    if self
                        .cx
                        .catalog
                        .find_component(x.namespace, x.desc.name)
                        .is_some() =>
                {
                    let (namespace, name) = (x.namespace, x.desc.name);
                    let span = value.span;
                    out.extend(self.attach_value_in(namespace, name, value, entity, span));
                }
                Ty::Error => {}
                Ty::Extern(x) => {
                    self.error(
                        codes::UNSUPPORTED_ITEM,
                        value.span,
                        format!(
                            "`{}::{}` has no exported component attachment",
                            x.namespace, x.desc.name
                        ),
                    );
                }
                other => {
                    let shown = self.show(&other);
                    self.error(
                        codes::UNSUPPORTED_ITEM,
                        value.span,
                        format!("`{shown}` is not a component"),
                    );
                }
            }
        }
        for (path, args) in construction {
            let path = format!("__macro_support::{path}");
            out.extend(self.native_step(&path, args, &[parent, entity], span));
        }
        self.complete_components(components, entity, &mut out);
        // A static `style:` applies before the widget is attached, its
        // `class:` list after, over the fields written so far.
        let authored = |class: fn(&Class<'_>) -> bool| {
            plan.authored().map(|(a, _)| a).find(|a| class(&a.class))
        };
        let preset =
            authored(|c| matches!(c, Class::Preset)).filter(|p| p.binding != Binding::Reactive);
        let classes = authored(|c| matches!(c, Class::Classes | Class::ResponsiveClasses(_)));
        let explicit = proc_macro2::Literal::u64_suffixed(plan.explicit_mask());
        let mut fields = StepArg::Value(Box::new(syn::parse_quote!(#explicit)));
        let preset = preset.map(|p| self.preset_parts(p.value, w, &mut out, span));
        if let Some(parts) = preset {
            // Native `StyleInput<(A, B)>` / `(A, B, C)` applies right-to-left,
            // threading `explicit | applied` so later elements take precedence.
            for (value, kind) in parts.into_iter().rev() {
                let explicit_arg = match &fields {
                    StepArg::Typed(place) => StepArg::Typed(place.clone()),
                    _ => StepArg::Value(Box::new(syn::parse_quote!(#explicit))),
                };
                if let Some(applied) = self.native_step(
                    &format!("ui::style::apply_preset_{kind}"),
                    vec![StepArg::Widget, StepArg::Lowered(value), explicit_arg],
                    &[parent, entity],
                    span,
                ) {
                    let ty = applied.ty.clone();
                    let local = self.new_local("__mirui_style_fields", ty.clone(), false, span);
                    let place = mk(ExprKind::Local(local), ty, span);
                    out.push(mk(
                        ExprKind::Assign(Box::new(place.clone()), Box::new(applied)),
                        Ty::Unit,
                        span,
                    ));
                    fields = StepArg::Typed(place);
                }
            }
        }
        use mirui_schema::widget::DefaultStyle;
        let rule = match owner {
            WidgetOwner::Local(id) => self
                .cx
                .component_styles
                .get(&id)
                .copied()
                .unwrap_or(DefaultStyle::Plain),
            WidgetOwner::Native(_, desc) => desc.default_style,
        };
        if rule != DefaultStyle::Plain
            || plan.explicit_mask() != 0
            || matches!(fields, StepArg::Typed(_))
        {
            let fields = match &fields {
                StepArg::Typed(place) => StepArg::Typed(place.clone()),
                _ => StepArg::Value(Box::new(syn::parse_quote!(#explicit))),
            };
            let rule = proc_macro2::Literal::u8_suffixed(rule as u8);
            let border = implied_border_width.is_some();
            out.extend(self.native_step(
                "ui::style::initialize_style",
                vec![
                    StepArg::Widget,
                    StepArg::Value(Box::new(syn::parse_quote!(#rule))),
                    StepArg::Value(Box::new(syn::parse_quote!(#explicit))),
                    fields,
                    StepArg::Value(Box::new(syn::parse_quote!(#border))),
                ],
                &[parent, entity],
                span,
            ));
        }
        // Its `id:`, inserted before it is attached as natively.
        if let Some(id) = authored(|c| matches!(c, Class::Id))
            && let Some(value) = self.named_id(id.value, span)
        {
            out.extend(self.attach_value("NamedId", value, entity, span));
        }
        out.extend(self.native_step(
            "__macro_support::finish_widget_static",
            vec![StepArg::Parent, StepArg::Widget],
            &[parent, entity],
            span,
        ));
        if let Some(classes) = classes {
            let static_names = static_class_names(classes.value);
            let names = match classes.binding {
                Binding::Static => match &static_names {
                    Some(names) => StepArg::Into(names),
                    None => StepArg::Into(classes.value),
                },
                Binding::Reactive | Binding::Responsive => StepArg::Value(Box::new(
                    syn::parse_quote!(::mirui::ui::ClassList::default()),
                )),
            };
            out.extend(self.native_step(
                "ui::style::install_classes",
                vec![StepArg::Widget, names, fields],
                &[parent, entity],
                span,
            ));
        }
        out
    }

    fn preset_kind_of(&self, ty: &Ty, w: &WidgetNodeIr) -> &'static str {
        let common = matches!(
            self.shallow(ty),
            Ty::Extern(x) if x.desc.name == "StylePreset" && x.arg.is_none()
        );
        if common { "common" } else { style_kind(w) }
    }

    /// The `style:` preset `value` of widget `w`, and the kind of style
    /// call it is applied with. A common `StylePreset` applies to any
    /// widget, as its generic `StyleInput<W>` impl does natively; a
    /// `StylePreset<Text>` or `StylePreset<Button>` only to its own.
    fn preset_kind(&mut self, value: &syn::Expr, w: &WidgetNodeIr) -> (Expr, &'static str) {
        let value = self.expr(value, None);
        let kind = self.preset_kind_of(&value.ty, w);
        (value, kind)
    }

    /// Lower a static `style:` value into one or more `(preset, kind)` parts
    /// in authored (left-to-right) order, supporting `(A, B)` and `(A, B, C)`
    /// tuples (matching native `StyleInput` impls). Multiple parts are bound
    /// left-to-right into locals in `out` so evaluation order matches Rust
    /// while application runs right-to-left for precedence.
    fn preset_parts(
        &mut self,
        value: &syn::Expr,
        w: &WidgetNodeIr,
        out: &mut Vec<Expr>,
        span: Span,
    ) -> Vec<(Expr, &'static str)> {
        if let syn::Expr::Tuple(tup) = value
            && matches!(tup.elems.len(), 2 | 3)
        {
            let mut parts = Vec::with_capacity(tup.elems.len());
            for elem in &tup.elems {
                let (expr, kind) = self.preset_kind(elem, w);
                let ty = expr.ty.clone();
                let local = self.new_local("__mirui_style_part", ty.clone(), false, span);
                let place = mk(ExprKind::Local(local), ty, span);
                out.push(mk(
                    ExprKind::Assign(Box::new(place.clone()), Box::new(expr)),
                    Ty::Unit,
                    span,
                ));
                parts.push((place, kind));
            }
            return parts;
        }
        let expr = self.expr(value, None);
        let ty = self.shallow(&expr.ty);
        if let Ty::Tuple(elems) = ty
            && matches!(elems.len(), 2 | 3)
        {
            let tup_ty = expr.ty.clone();
            let tup_local = self.new_local("__mirui_style_tuple", tup_ty.clone(), false, span);
            let tup_place = mk(ExprKind::Local(tup_local), tup_ty, span);
            out.push(mk(
                ExprKind::Assign(Box::new(tup_place.clone()), Box::new(expr)),
                Ty::Unit,
                span,
            ));
            return elems
                .into_iter()
                .enumerate()
                .map(|(i, ety)| {
                    let kind = self.preset_kind_of(&ety, w);
                    let field = mk(
                        ExprKind::Field(Box::new(tup_place.clone()), i as u32),
                        ety,
                        span,
                    );
                    (field, kind)
                })
                .collect();
        }
        let kind = self.preset_kind_of(&expr.ty, w);
        vec![(expr, kind)]
    }

    /// The run of a `style: $ ..` binding: applying the preset read over
    /// the fields the previous run applied.
    fn style_bind(
        &mut self,
        w: &WidgetNodeIr,
        plan: &WidgetPlan<'_>,
        parent: LocalId,
        entity: LocalId,
    ) -> Option<Box<StyleBind>> {
        let (preset, at) = plan
            .authored()
            .find(|(a, _)| matches!(a.class, Class::Preset) && a.binding == Binding::Reactive)?;
        let span = Span::of(self.file, at);
        let mask = Ty::Int(IntTy::U64);
        let applied = self.new_local("__mirui_style_applied", mask.clone(), false, span);
        let initial = self.new_local("__mirui_style_initial", Ty::Bool, false, span);
        let explicit = proc_macro2::Literal::u64_suffixed(plan.explicit_mask());
        let preset_expr = self.reactive_expr(preset.value);
        let outer = std::mem::replace(&mut self.in_style_binding, true);
        let (value, kind) = self.preset_kind(&preset_expr, w);
        self.in_style_binding = outer;
        let apply = self.native_step(
            &format!("ui::style::apply_style_binding_{kind}"),
            vec![
                StepArg::Widget,
                StepArg::Lowered(value),
                StepArg::Value(Box::new(syn::parse_quote!(#explicit))),
                StepArg::Typed(mk(ExprKind::Local(applied), mask, span)),
                StepArg::Typed(mk(ExprKind::Local(initial), Ty::Bool, span)),
            ],
            &[parent, entity],
            span,
        )?;
        Some(Box::new(StyleBind {
            apply,
            applied,
            initial,
        }))
    }

    /// Construct the initial struct value for a module-local `#[component]`
    /// custom widget instantiated directly in `ui!`, using its named field
    /// attributes and falling back to `Default::default()` for omitted fields.
    fn local_component_widget_value(
        &mut self,
        w: &WidgetNodeIr,
        plan: &WidgetPlan<'_>,
        comp_id: DefId,
        span: Span,
    ) -> Option<Expr> {
        let ident = &w.name;
        let fields_shape = match &self.cx.def(comp_id).node {
            ItemNode::Struct(s) => s.fields.clone(),
            _ => return None,
        };
        let expr: syn::Expr = match &fields_shape {
            syn::Fields::Unit => syn::parse_quote!(#ident),
            syn::Fields::Unnamed(_) => {
                syn::parse_quote!(<#ident as ::core::default::Default>::default())
            }
            syn::Fields::Named(named) => {
                let mut given = BTreeSet::new();
                let mut inits = Vec::new();
                for (a, _) in plan.authored() {
                    match &a.class {
                        Class::Field => {
                            let field_ident = quote::format_ident!("{}", a.name);
                            let val = a.value;
                            given.insert(a.name.clone());
                            inits.push(quote::quote!(#field_ident: #val));
                        }
                        Class::BoundField => {
                            let field_ident = quote::format_ident!("{}", a.name);
                            let val = self.reactive_expr(a.value);
                            given.insert(a.name.clone());
                            inits.push(quote::quote!(#field_ident: #val));
                        }
                        _ => {}
                    }
                }
                let all_given = named.named.iter().all(|f| {
                    f.ident
                        .as_ref()
                        .is_some_and(|id| given.contains(&id.unraw().to_string()))
                });
                if all_given {
                    syn::parse_quote!(#ident { #(#inits,)* })
                } else {
                    syn::parse_quote!(#ident { #(#inits,)* ..::core::default::Default::default() })
                }
            }
        };
        let ty = Ty::Adt(comp_id);
        let value = self.expr(&expr, Some(&ty));
        let _ = span;
        Some(self.coerce(value, &ty))
    }

    fn local_field_place(
        &mut self,
        comp_id: DefId,
        entity: LocalId,
        field_name: &str,
        span: Span,
    ) -> Option<Expr> {
        let (field_idx, field_ty) = {
            let adt = self.cx.adt(comp_id)?;
            let variant = adt.variants.first()?;
            let (idx, field) = variant
                .fields
                .iter()
                .enumerate()
                .find(|(_, f)| f.name == field_name)?;
            (idx as u32, field.ty.clone())
        };
        let row = mk(
            ExprKind::ComponentRow {
                entity,
                comp: crate::thir::CompRef::Local(comp_id),
            },
            Ty::Ref(true, Box::new(Ty::Adt(comp_id))),
            span,
        );
        Some(mk(
            ExprKind::Field(Box::new(row), field_idx),
            field_ty,
            span,
        ))
    }

    /// Reactive field update for a `${ ... }` field on a module-local
    /// `#[component]` custom widget: writes the field in place on `entity`.
    fn local_component_bound_field(
        &mut self,
        comp_id: DefId,
        entity: LocalId,
        field_name: &str,
        value: &syn::Expr,
        span: Span,
    ) -> Option<Expr> {
        let place = self.local_field_place(comp_id, entity, field_name, span)?;
        let rhs = self.expr_coerce(&self.reactive_expr(value), &place.ty);
        Some(mk(
            ExprKind::Assign(Box::new(place), Box::new(rhs)),
            Ty::Unit,
            span,
        ))
    }

    /// A module-local widget owns its fields directly. Evaluate all participating
    /// bindings in one effect, then call the constraints on that snapshot before
    /// writing any field. Unbound requests come from the current component row.
    fn local_constraint_binding(
        &mut self,
        id: DefId,
        entity: LocalId,
        plan: Option<&WidgetPlan<'_>>,
        members: &[crate::component::constraint::Member],
        span: Span,
    ) -> Option<UiProp> {
        let places = members
            .iter()
            .map(|m| self.local_field_place(id, entity, &m.name.to_string(), span))
            .collect::<Option<Vec<_>>>()?;
        let mut stmts = Vec::new();
        let mut inputs = Vec::new();
        let mut reactive = false;
        self.scopes.push(Vec::new());
        for (member, place) in members.iter().zip(&places) {
            let bound = plan.and_then(|plan| {
                plan.authored()
                    .find(|(a, _)| member.name == a.name && matches!(a.class, Class::BoundField))
            });
            let value = match bound {
                Some((a, _)) => self.expr_coerce(&self.reactive_expr(a.value), &place.ty),
                None => place.clone(),
            };
            reactive |= bound.is_some();
            let name = self.fresh_ident("input");
            let (stmt, local) = self.temp_stmt(&name, value, false);
            stmts.push(stmt);
            inputs.push((name, local, bound.is_some()));
        }
        // Resolve Self and private functions at the declaration. Binding
        // expressions above use the caller's module and lexical scope.
        let def = self.cx.def(id);
        let (module, file) = (self.module, self.file);
        self.module = def.module;
        self.file = def.file;
        let self_ty = self.self_ty.replace(Ty::Adt(id));
        let mut writes = Vec::new();
        for (i, (member, place)) in members.iter().zip(places).enumerate() {
            let next = if let Some(call) = &member.constraint {
                let function = &call.function;
                let args = call.arguments.iter().map(|arg| {
                    let slot = members
                        .iter()
                        .position(|m| m.name == *arg)
                        .expect("validated input");
                    &inputs[slot].0
                });
                let call: syn::Expr =
                    syn::parse_quote_spanned!(function.span()=> #function(#(#args),*));
                let value = self.expr_coerce(&call, &place.ty);
                let name = self.fresh_ident("effective");
                let (stmt, local) = self.temp_stmt(&name, value, false);
                stmts.push(stmt);
                // Later constraints read this effective value. Writes to the
                // component row still wait for the entire group to resolve.
                inputs[i].0 = name;
                mk(ExprKind::Local(local), place.ty.clone(), span)
            } else if inputs[i].2 {
                mk(ExprKind::Local(inputs[i].1), place.ty.clone(), span)
            } else {
                continue;
            };
            writes.push(Stmt::Expr(mk(
                ExprKind::Assign(Box::new(place), Box::new(next)),
                Ty::Unit,
                span,
            )));
        }
        self.scopes.pop();
        self.self_ty = self_ty;
        self.module = module;
        self.file = file;
        stmts.extend(writes);
        Some(UiProp {
            span,
            reactive,
            layout: Vec::new(),
            apply: PropApply::Call(mirui_schema::prop::PropertyEffectRole::Display),
            value: mk(ExprKind::Block(Block { stmts, tail: None }), Ty::Unit, span),
        })
    }

    /// The component of a widget that is one (`ProgressBar`, `Slider`,
    /// `TextInput`, ..), as the native expansion inserts it: its default
    /// (`new()` for a text-editing widget) with the static fields written
    /// over it. A text-editing widget with a `capacity:` or
    /// `preedit_capacity:` also gets a `TextEditing` reserved for it.
    /// Text, labelled and page widgets insert theirs elsewhere.
    fn component_insert(
        &mut self,
        w: &WidgetNodeIr,
        owner: WidgetOwner,
        plan: &WidgetPlan<'_>,
        entity: LocalId,
        span: Span,
    ) -> Vec<Expr> {
        use mirui_schema::widget::WidgetDescriptor;
        let name = w.name.to_string();
        let Some(desc) = mirui_schema::widget::widget_by_name(&name) else {
            let (ns, widget) = owner.native().expect("native definition");
            let out: Vec<Expr> = self
                .described_insert(ns, widget.name, entity, span)
                .into_iter()
                .collect();

            return out;
        };
        if !matches!(w.kind, crate::ui::UiWidgetKind::Component)
            || desc.is_content_widget()
            || WidgetDescriptor::has_label(desc)
            || desc.is_page_widget()
        {
            return Vec::new();
        }
        let editing = desc.is_text_editing_widget();
        let ident = quote::format_ident!("{name}");
        // A component style field through its `with_<name>` setter, in
        // the order written, as the native expansion chains them.
        let setters = plan
            .authored()
            .map(|(a, _)| a)
            .filter(|a| matches!(a.class, Class::ComponentSetter))
            .map(|a| {
                let method = quote::format_ident!("with_{}", a.name);
                let value = a.value;
                quote::quote!(.#method(#value))
            });
        let value: syn::Expr = if let Some(input) = desc.required_input() {
            let Some(value) = plan
                .authored()
                .find(|(a, _)| a.name == input)
                .map(|(a, _)| a.value)
            else {
                return Vec::new();
            };
            syn::parse_quote!(::mirui::ui::widgets::#ident::new(#value) #(#setters)*)
        } else if editing {
            syn::parse_quote!(::mirui::ui::widgets::#ident::new() #(#setters)*)
        } else {
            syn::parse_quote!(::mirui::ui::widgets::#ident::default() #(#setters)*)
        };
        let mut value = self.expr(&value, None);
        let fields: Vec<_> = plan
            .authored()
            .map(|(a, _)| a)
            .filter(|a| {
                a.binding == Binding::Static
                    && matches!(a.class, Class::Field)
                    && desc.required_input() != Some(a.name.as_str())
            })
            .collect();
        if !fields.is_empty() {
            value = self.write_fields(value, &fields, span);
        }
        let mut out: Vec<Expr> = self
            .attach_value(&name, value, entity, span)
            .into_iter()
            .collect();
        if editing {
            let find = |preedit: bool| {
                plan.authored()
                    .map(|(a, _)| a)
                    .find(|a| matches!(a.class, Class::Capacity { preedit: p } if p == preedit))
                    .map(|a| a.value)
            };
            let capacity = find(false).map(|c| {
                quote::quote! {
                    .with_capacity(#c).expect("TextEditing capacity could not be reserved")
                }
            });
            let preedit = find(true).map(|c| {
                quote::quote! {
                    .with_preedit_capacity(#c)
                        .expect("TextEditing preedit capacity could not be reserved")
                }
            });
            if capacity.is_some() || preedit.is_some() {
                let editing: syn::Expr = syn::parse_quote!(
                    ::mirui::ui::widgets::TextEditing::default() #capacity #preedit
                );
                let editing = self.expr(&editing, None);
                out.extend(self.attach_value("TextEditing", editing, entity, span));
            }
        }

        out
    }

    /// The paragraph of a text widget: its `paragraph:` value, or the
    /// widget's default when only parts are given, with each part written
    /// over it in the native expansion's order.
    fn paragraph(&self, w: &WidgetNodeIr, plan: &WidgetPlan<'_>) -> Option<syn::Expr> {
        let authored = || plan.authored().map(|(a, _)| a);
        let given = authored()
            .find(|a| matches!(a.class, Class::Paragraph))
            .map(|a| a.value.clone());
        let parts: Vec<_> = authored()
            .filter_map(|a| match &a.class {
                Class::ParagraphPart(key) => Some((*key, a.value)),
                _ => None,
            })
            .collect();
        if parts.is_empty() {
            return given;
        }
        let mut paragraph = given.unwrap_or_else(|| {
            let label = mirui_schema::widget::widget_by_name(&w.name.to_string())
                .and_then(mirui_schema::widget::WidgetDescriptor::default_paragraph)
                == Some(mirui_schema::text::ParagraphBase::Label);
            if label {
                syn::parse_quote!(::mirui::ui::widgets::ParagraphStyle::label())
            } else {
                syn::parse_quote!(::mirui::ui::widgets::ParagraphStyle::new())
            }
        });
        for (_, key) in crate::resolve::PARAGRAPH_OVERRIDES {
            if let Some((_, value)) = parts.iter().find(|(k, _)| *k == key) {
                let method = syn::Ident::new(key.method(), proc_macro2::Span::call_site());
                paragraph = syn::parse_quote!((#paragraph).#method(#value));
            }
        }
        Some(paragraph)
    }

    /// The `Text` of a text widget, as the native expansion inserts it: an
    /// empty one reserved for its `capacity` and filled with the static text
    /// unless the text is bound, or one holding the static text, laid out
    /// with the widget's `paragraph` when given.
    fn text_insert(
        &mut self,
        w: &WidgetNodeIr,
        plan: &WidgetPlan<'_>,
        parent: LocalId,
        entity: LocalId,
        span: Span,
    ) -> Vec<Expr> {
        if !holds_text(w) {
            return Vec::new();
        }
        let labelled = labelled(w);
        let find = |class: fn(&Class<'_>) -> bool| plan.authored().find(|(a, _)| class(&a.class));
        let primary = find(|c| matches!(c, Class::PrimaryText));
        let text: syn::Expr =
            primary.map_or_else(|| syn::parse_quote!(""), |(a, _)| a.value.clone());
        let paragraph = self.paragraph(w, plan);
        let paragraph = paragraph.as_ref();
        let bound = find(|c| matches!(c, Class::Bound(p) if p.rust_name == "TextContent"));
        let locals = [parent, entity];
        let mut out = Vec::new();
        // A labelled widget's own component first, then its label.
        if labelled {
            let name = w.name.to_string();
            let ident = quote::format_ident!("{name}");
            let value: syn::Expr = syn::parse_quote!(::mirui::ui::widgets::#ident::default());
            let mut value = self.expr(&value, None);
            // Its static fields are written over the default, as the
            // native expansion writes them before inserting it.
            let fields: Vec<_> = plan
                .authored()
                .map(|(a, _)| a)
                .filter(|a| {
                    a.binding == Binding::Static
                        && match &a.class {
                            Class::Field => true,
                            Class::Style(spec) => spec.target == StyleTarget::Button,
                            _ => false,
                        }
                })
                .collect();
            if !fields.is_empty() {
                value = self.write_fields(value, &fields, span);
            }
            out.extend(self.attach_value(&name, value, entity, span));
        }
        if let Some((capacity, at)) = find(|c| matches!(c, Class::Capacity { preedit: false })) {
            let capacity = capacity.value;
            let paragraph: syn::Expr = match paragraph {
                Some(p) => syn::parse_quote!(Some(#p)),
                None => syn::parse_quote!(None),
            };
            let (path, what) = if labelled {
                ("__macro_support::widget::insert_bounded_label", "Button")
            } else {
                ("__macro_support::widget::insert_bounded_text", "Text")
            };
            let span = Span::of(self.file, at);
            let reserve = self.native_step(
                path,
                vec![
                    StepArg::Widget,
                    StepArg::Value(Box::new(syn::parse_quote!((#capacity) as u32))),
                    StepArg::Value(Box::new(paragraph)),
                ],
                &locals,
                span,
            );
            if let Some(reserve) = reserve {
                let v = self.fresh_ident("reserved");
                let message = format!("{what} capacity could not be reserved");
                // Reserving an empty label can only fail to allocate its storage.
                // Keep the requested size in the trap without importing the
                // entire native Debug formatter for a generated expect call.
                let sized = format!("{message} ({{}} bytes)");
                let body: syn::Expr = syn::parse_quote! {
                    match #v {
                        Ok(_) => (),
                        Err(::mirui::ui::widgets::text::TextContentError::ReserveFailed { capacity }) =>
                            __mir_trap!(3, format!(#sized, capacity)),
                        Err(_) => __mir_trap!(3, #message),
                    }
                };
                out.push(self.with_bindings(
                    vec![(v, reserve, false)],
                    &body,
                    Some(&Ty::Unit),
                    span,
                ));
            }
            if bound.is_none() {
                if let Some((primary, at)) = primary {
                    let span = Span::of(self.file, at);
                    let direct_fmt = matches!(
                        primary.value,
                        syn::Expr::Macro(m)
                            if m.mac.path.is_ident("format") || m.mac.path.is_ident("format_args")
                    );
                    if direct_fmt {
                        out.extend(self.native_step(
                            "ui::property::set_bounded_text",
                            vec![
                                StepArg::Widget,
                                StepArg::Value(Box::new(syn::parse_quote!((#capacity) as u32))),
                                StepArg::Value(Box::new(formatted(&text))),
                            ],
                            &locals,
                            span,
                        ));
                    } else {
                        let value = self.expr(primary.value, None);
                        let i18n_step = match self.shallow(&value.ty) {
                            Ty::Extern(x)
                                if x.namespace == FRAMEWORK && x.desc.name == "Localized" =>
                            {
                                Some("__macro_support::widget::set_bounded_localized")
                            }
                            Ty::Extern(x)
                                if x.namespace == FRAMEWORK && x.desc.name == "Phrase" =>
                            {
                                Some("__macro_support::widget::set_bounded_phrase")
                            }
                            _ => None,
                        };
                        if let Some(step) = i18n_step {
                            out.extend(self.native_step(
                                step,
                                vec![
                                    StepArg::Widget,
                                    StepArg::Value(Box::new(syn::parse_quote!((#capacity) as u32))),
                                    StepArg::Typed(value),
                                ],
                                &locals,
                                span,
                            ));
                        } else {
                            let v = self.fresh_ident("text");
                            let fmt: syn::Expr = syn::parse_quote!(format!("{}", #v).as_str());
                            let str_ty = Ty::Ref(false, Box::new(Ty::Str));
                            let fmt = self.with_bindings(
                                vec![(v, value, false)],
                                &fmt,
                                Some(&str_ty),
                                span,
                            );
                            out.extend(self.native_step(
                                "ui::property::set_bounded_text",
                                vec![
                                    StepArg::Widget,
                                    StepArg::Value(Box::new(syn::parse_quote!((#capacity) as u32))),
                                    StepArg::Typed(fmt),
                                ],
                                &locals,
                                span,
                            ));
                        }
                    }
                } else {
                    out.extend(self.native_step(
                        "ui::property::set_bounded_text",
                        vec![
                            StepArg::Widget,
                            StepArg::Value(Box::new(syn::parse_quote!((#capacity) as u32))),
                            StepArg::Value(Box::new(syn::parse_quote!(""))),
                        ],
                        &locals,
                        span,
                    ));
                }
            }
        } else if let Some((primary, at)) = primary {
            let span = Span::of(self.file, at);
            let value = self.expr(primary.value, None);
            let is_text_component = matches!(
                self.shallow(&value.ty),
                Ty::Extern(x)
                    if x.namespace == FRAMEWORK
                        && matches!(x.desc.name, "Phrase" | "Localized" | "Text")
            );
            if is_text_component {
                out.extend(self.insert_text_component(value, paragraph, labelled, entity, span));
            } else if let Some(paragraph) = paragraph {
                out.extend(self.native_step(
                    "__macro_support::widget::insert_text_paragraph",
                    vec![
                        StepArg::Widget,
                        StepArg::Lowered(value),
                        StepArg::Into(paragraph),
                    ],
                    &locals,
                    span,
                ));
            } else if labelled {
                out.extend(self.native_step(
                    "__macro_support::widget::insert_label",
                    vec![StepArg::Widget, StepArg::Lowered(value)],
                    &locals,
                    span,
                ));
            } else {
                out.extend(self.native_step(
                    "__macro_support::widget::insert_text",
                    vec![StepArg::Widget, StepArg::Lowered(value)],
                    &locals,
                    span,
                ));
            }
        } else if let Some(paragraph) = paragraph {
            out.extend(self.native_step(
                "__macro_support::widget::insert_text_paragraph",
                vec![
                    StepArg::Widget,
                    StepArg::Into(&text),
                    StepArg::Into(paragraph),
                ],
                &locals,
                span,
            ));
        } else if !labelled {
            out.extend(self.native_step(
                "__macro_support::widget::insert_text",
                vec![StepArg::Widget, StepArg::Into(&text)],
                &locals,
                span,
            ));
        }

        out
    }

    /// Build a `Text` component from a `Phrase`, `Localized` or `Text` value
    /// (with `paragraph`, or `ParagraphStyle::label()` for a labelled widget),
    /// matching `TextValue` in `mirui::ui::construction::widget`.
    fn insert_text_component(
        &mut self,
        value: Expr,
        paragraph: Option<&syn::Expr>,
        labelled: bool,
        entity: LocalId,
        span: Span,
    ) -> Option<Expr> {
        let found = self.shallow(&value.ty);
        let Ty::Extern(x) = found else {
            return None;
        };
        let text_ty = self.lower_ty(&syn::parse_quote!(::mirui::ui::widgets::Text));
        let Ty::Extern(text_extern) = &text_ty else {
            return None;
        };
        let mut text_val = if x.desc.name == "Text" {
            value
        } else {
            self.described_into(value, text_extern, span)
        };
        let effective_paragraph: Option<syn::Expr> = match paragraph {
            Some(p) => Some(p.clone()),
            None if labelled => Some(syn::parse_quote!(
                ::mirui::ui::widgets::ParagraphStyle::label()
            )),
            None => None,
        };
        if let Some(p) = effective_paragraph {
            let v = self.fresh_ident("text");
            let body: syn::Expr = syn::parse_quote!(#v.with_paragraph(#p));
            text_val = self.with_bindings(vec![(v, text_val, false)], &body, Some(&text_ty), span);
        }
        self.attach_value("Text", text_val, entity, span)
    }

    /// The run of a `$` text binding: the value formatted and applied to
    /// the widget's text, into its reserved storage when it has a capacity.
    fn text_bind(
        &mut self,
        w: &WidgetNodeIr,
        plan: &WidgetPlan<'_>,
        parent: LocalId,
        entity: LocalId,
    ) -> Option<Expr> {
        if !holds_text(w) {
            return None;
        }
        let (bound, at) = plan
            .authored()
            .find(|(a, _)| matches!(a.class, Class::Bound(p) if p.rust_name == "TextContent"))?;
        let span = Span::of(self.file, at);
        let value = self.reactive_expr(bound.value);
        let text = formatted(&value);
        let capacity = plan
            .authored()
            .find(|(a, _)| matches!(a.class, Class::Capacity { preedit: false }));
        let (path, args) = match capacity {
            Some((capacity, _)) => {
                let capacity = capacity.value;
                (
                    "ui::property::set_bounded_text",
                    vec![
                        StepArg::Widget,
                        StepArg::Value(Box::new(syn::parse_quote!((#capacity) as u32))),
                        StepArg::Value(Box::new(text)),
                    ],
                )
            }
            None => (
                "ui::property::apply_text_str",
                vec![StepArg::Widget, StepArg::Value(Box::new(text))],
            ),
        };
        self.native_step(path, args, &[parent, entity], span)
    }

    /// The run of a `class: $ ..` binding: replacing the widget's class
    /// list with the value read.
    fn class_bind(
        &mut self,
        plan: &WidgetPlan<'_>,
        parent: LocalId,
        entity: LocalId,
    ) -> Option<Expr> {
        let (classes, at) = plan
            .authored()
            .find(|(a, _)| matches!(a.class, Class::Classes) && a.binding == Binding::Reactive)?;
        let span = Span::of(self.file, at);
        // A string literal goes through the step the native expansion
        // takes for one, which borrows it instead of building a list.
        let class_expr = self.reactive_expr(classes.value);
        let value = match static_class_names(&class_expr) {
            Some(names) => self.expr(&names, None),
            None => self.expr(&class_expr, None),
        };
        let found = self.shallow(&value.ty);
        if matches!(&found, Ty::Ref(_, inner) if **inner == Ty::Str) {
            return self.native_step(
                "ui::style::replace_class_str",
                vec![StepArg::Widget, StepArg::Typed(value)],
                &[parent, entity],
                span,
            );
        }
        self.native_step(
            "ui::style::replace_classes",
            vec![StepArg::Widget, StepArg::Lowered(value)],
            &[parent, entity],
            span,
        )
    }

    /// A call on the `cx` scope a native `#[compose]` is given, in the
    /// statements before its `ui!` tree: `cx.paths().insert_static(..)` and
    /// `cx.paths().insert(..)` make a path in the path store, through the
    /// framework steps of the same meaning. Any other use of `cx` is an
    /// error. `None` when `m` is not called on `cx`.
    pub(super) fn scope_call(&mut self, m: &syn::ExprMethodCall) -> Option<Expr> {
        let span = self.span(m);
        let on_cx = |e: &syn::Expr| matches!(e, syn::Expr::Path(p) if p.qself.is_none() && p.path.is_ident("cx"));
        let (accessor, method) = match m.receiver.as_ref() {
            syn::Expr::MethodCall(inner) if on_cx(&inner.receiver) => (Some(inner), &m.method),
            r if on_cx(r) => (None, &m.method),
            _ => return None,
        };
        if !self.composing || self.lookup_local("cx").is_some() {
            return None;
        }
        let step = match accessor {
            Some(inner) if inner.method == "paths" && inner.args.is_empty() => {
                match method.to_string().as_str() {
                    "insert_static" => Some("insert_static_path"),
                    "insert" => Some("insert_path"),
                    _ => None,
                }
            }
            _ => None,
        };
        let Some(step) = step else {
            let written = match accessor {
                Some(inner) => format!("cx.{}().{method}(..)", inner.method),
                None => format!("cx.{method}(..)"),
            };
            self.push_diag(
                Diagnostic::error(
                    codes::UNSUPPORTED_EXPR,
                    span,
                    format!("`{written}` is not supported in a dynamic module yet"),
                )
                .help("of the compose scope `cx`, a dynamic module makes paths with `cx.paths().insert_static(..)` and `cx.paths().insert(..)`"),
            );
            return Some(err_expr(span));
        };
        let [arg] = m.args.iter().collect::<Vec<_>>()[..] else {
            self.error(
                codes::WRONG_ARG_COUNT,
                span,
                format!(
                    "`{method}` takes 1 argument but {} were supplied",
                    m.args.len()
                ),
            );
            return Some(err_expr(span));
        };
        let call = self.native_step(
            &format!("__macro_support::widget::{step}"),
            vec![StepArg::Value(Box::new(arg.clone()))],
            &[],
            span,
        );
        Some(call.unwrap_or_else(|| err_expr(span)))
    }

    /// A call of the framework function at `path` with `args`;
    /// `locals` are the parent and the widget.
    fn native_step(
        &mut self,
        path: &str,
        args: Vec<StepArg<'_>>,
        locals: &[LocalId],
        span: Span,
    ) -> Option<Expr> {
        let catalog = self.cx.catalog;
        let found = catalog
            .find_fn(FRAMEWORK, path)
            .and_then(|e| Some((e.namespace, e.id?, e.item)));
        let Some((namespace, id, item @ CallableRef::Fn { item: desc, .. })) = found else {
            self.error(
                codes::UNRESOLVED_NAME,
                span,
                format!("`{path}` is missing from the API catalog"),
            );
            return None;
        };
        if desc.params.len() != args.len() {
            self.error(
                codes::WRONG_ARG_COUNT,
                span,
                format!("`{path}` takes {} argument(s)", desc.params.len()),
            );
            return None;
        }
        let mut lowered = Vec::with_capacity(args.len());
        for (arg, param) in args.into_iter().zip(desc.params) {
            let ty = self.cx.ty_from_ref(&param.ty, span);
            let value = match arg {
                StepArg::Parent | StepArg::Widget => {
                    let local = locals[usize::from(matches!(arg, StepArg::Widget))];
                    mk(ExprKind::Local(local), ty.clone(), span)
                }
                StepArg::Into(value) => self.ui_value(value, &ty),
                StepArg::Lowered(e) => self.ui_value_of(e, &ty),
                StepArg::Value(value) => {
                    let e = self.expr(&value, Some(&ty));
                    self.coerce(e, &ty)
                }
                StepArg::Typed(e) => e,
            };
            lowered.push(value);
        }
        let ret = self.cx.ty_from_ref(&desc.ret, span);
        Some(mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace,
                    id,
                    item,
                },
                args: lowered,
            },
            ret,
            span,
        ))
    }

    /// The `NamedId` of `id: name`, through its described constructor.
    fn named_id(&mut self, name: &syn::Expr, span: Span) -> Option<Expr> {
        let catalog = self.cx.catalog;
        let found = catalog
            .find_component(FRAMEWORK, "NamedId")
            .zip(catalog.find_type(FRAMEWORK, "NamedId"));
        let Some((entry, ty)) = found else {
            self.error(
                codes::UNRESOLVED_NAME,
                span,
                "`NamedId` is missing from the API catalog",
            );
            return None;
        };
        let [param] = entry.item.params else {
            return None;
        };
        let pty = self.cx.ty_from_ref(&param.ty, span);
        // `NamedId::new(impl Into<Cow<'static, str>>)`: the literal, as
        // a `String` value converts it.
        let value = self.ui_value(name, &pty);
        Some(mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace: entry.namespace,
                    id: entry.id?,
                    item: CallableRef::ComponentNew(entry.item),
                },
                args: vec![value],
            },
            self.cx.extern_ty(entry.namespace, ty),
            span,
        ))
    }

    /// The component of described widget `name` at its default value,
    /// inserted as native `ui!` inserts it after the builder steps.
    fn described_insert(
        &mut self,
        ns: &str,
        name: &str,
        entity: LocalId,
        span: Span,
    ) -> Option<Expr> {
        let Some(entry) = self.cx.catalog.find_callable(
            ns,
            &mut |c| matches!(c, CallableRef::WidgetInsert(w) if w.name == name),
        ) else {
            self.error(
                codes::UNRESOLVED_NAME,
                span,
                format!("widget `{ns}::{name}` has no insertion operation"),
            );
            return None;
        };
        let (namespace, id, item) = (entry.namespace, entry.id?, entry.item);
        let entity_ty = self.locals[entity.0 as usize].ty.clone();
        Some(mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace,
                    id,
                    item,
                },
                args: vec![mk(ExprKind::Local(entity), entity_ty, span)],
            },
            Ty::Unit,
            span,
        ))
    }

    /// [`Self::attach`] of a value already lowered.
    fn attach_value(
        &mut self,
        name: &str,
        value: Expr,
        entity: LocalId,
        span: Span,
    ) -> Option<Expr> {
        self.attach_value_in(FRAMEWORK, name, value, entity, span)
    }

    /// [`Self::attach_value`] of a component described in `namespace`.
    pub(super) fn attach_value_in(
        &mut self,
        namespace: &str,
        name: &str,
        value: Expr,
        entity: LocalId,
        span: Span,
    ) -> Option<Expr> {
        let catalog = self.cx.catalog;
        let found = catalog.find_callable(
            namespace,
            &mut |c| matches!(c, CallableRef::ComponentAttach(c) if c.name == name),
        );
        let Some((namespace, id, item)) = found.and_then(|e| Some((e.namespace, e.id?, e.item)))
        else {
            self.error(
                codes::UNRESOLVED_NAME,
                span,
                format!("`{name}` is missing from the API catalog"),
            );
            return None;
        };
        let entity_ty = self.locals[entity.0 as usize].ty.clone();
        Some(mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace,
                    id,
                    item,
                },
                args: vec![mk(ExprKind::Local(entity), entity_ty, span), value],
            },
            Ty::Unit,
            span,
        ))
    }

    /// `value`, a described component struct, with the static `fields`
    /// written over it: each value converts into its field's type as the
    /// native `__c.field = (value).into()` does.
    fn write_fields(&mut self, value: Expr, fields: &[&Authored<'_>], span: Span) -> Expr {
        let ty = self.shallow(&value.ty);
        let Ty::Extern(x) = &ty else {
            return value;
        };
        let struct_fields = match x.desc.kind {
            mirui_schema::api::TypeKind::Struct { fields, .. } => Some(fields),
            mirui_schema::api::TypeKind::Opaque { .. } => None,
            _ => return value,
        };
        let component = self.fresh_ident("component");
        let mut bindings = vec![(component.clone(), value, true)];
        let mut writes = Vec::new();
        for a in fields {
            let field_ty = match struct_fields {
                Some(described) => described
                    .iter()
                    .find(|fd| fd.name == a.name)
                    .map(|fd| &fd.ty),
                None => self
                    .handle_field(x, &a.name)
                    .and_then(|entry| match entry.item {
                        CallableRef::Method { item, .. } => Some(&item.ret),
                        _ => None,
                    }),
            };
            let Some(field_ty) = field_ty else {
                self.error(
                    codes::NO_FIELD,
                    span,
                    format!(
                        "component `{}` has no field `{}` typed code reaches",
                        x.desc.name, a.name
                    ),
                );
                continue;
            };
            let field_ty = self.cx.ty_from_ref(field_ty, span);
            let v = self.fresh_ident("field");
            // Match `mirui-macros`: bare float literals assign directly without `.into()`
            // so `Fixed` component fields reject them as native `ui!` does.
            let converted = if matches!(
                a.value,
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Float(_),
                    ..
                })
            ) {
                let raw = self.expr(a.value, Some(&field_ty));
                let coerced = self.coerce(raw, &field_ty);
                if self.shallow(&coerced.ty) != self.shallow(&field_ty) {
                    err_expr(coerced.span)
                } else {
                    coerced
                }
            } else {
                self.ui_value(a.value, &field_ty)
            };
            bindings.push((v.clone(), converted, false));
            let name = quote::format_ident!("{}", a.name);
            writes.push(quote::quote!(#component.#name = #v;));
        }
        let body: syn::Expr = syn::parse_quote!({
            #(#writes)*
            #component
        });
        self.with_bindings(bindings, &body, Some(&ty), span)
    }

    /// `on E(handler::callback(args))`, `on E { .. }` or `on E(|event| ..)`
    /// (see [`crate::hir::compose`]).
    fn ui_event(&mut self, e: &EventHandlerIr, widget: WidgetOwner) -> Option<UiEvent> {
        let span = self.span(&e.name);
        let bound = self.event_bind(e, widget, span)?;
        if let Some(c) = crate::hir::compose::inline_closure(&e.callback) {
            let (body, deferred) = self.ui_inline(c, bound.payload, bound.consumable, span)?;
            return Some(UiEvent {
                span,
                bind: bound.bind,
                handler: UiHandler::Inline(body),
                options: bound.options,
                deferred,
            });
        }
        let UiBound { bind, options, .. } = bound;
        let (syn::Expr::Call(call), Some(handler_path)) = (&e.callback, handler_path(&e.callback))
        else {
            let at = self.span(&e.callback);
            self.error(
                codes::UNSUPPORTED_EXPR,
                at,
                "this event handler form is not compiled by the typed pipeline yet",
            );
            return None;
        };
        let at = self.span(&call.func);
        let def = match self.resolve_value_path(&handler_path, at) {
            Some(ValueTarget::Res(Res::Def(def)))
                if self.cx.def(def).kind == crate::hir::DefKind::Fn =>
            {
                def
            }
            // Reported where the path failed to resolve.
            None => return None,
            Some(_) => {
                let shown = quote::ToTokens::to_token_stream(&handler_path).to_string();
                self.error(
                    codes::UNRESOLVED_NAME,
                    at,
                    format!("`{shown}` is not an `#[event]` fn of this module"),
                );
                return None;
            }
        };
        let sig = self.cx.fn_sig(def, None);
        let handler = self.cx.instance(def, None);
        let deferred = match &self.cx.def(def).node {
            ItemNode::Fn { sig, .. } => sig.inputs.iter().any(|input| {
                matches!(input, syn::FnArg::Typed(pt)
                    if matches!(parse_role_type(&pt.ty), Ok(ComposeParamKind::Commands)))
            }),
            _ => false,
        };
        // The installation parameters: all but the entity.
        let entity = self.entity_ty(span);
        let installs = sig.params.iter().filter(|t| Some(*t) != entity.as_ref());
        let mut args = Vec::new();
        for (arg, ty) in call.args.iter().zip(installs) {
            let value = match crate::hir::compose::model_arg(arg) {
                Some(model) if matches!(ty, Ty::Ref(..)) => {
                    // A handler takes a reference to the handle it captured.
                    let model = match ty {
                        Ty::Ref(_, inner) if matches!(**inner, Ty::Ref(..) | Ty::Model(_)) => {
                            format!("&{model}")
                        }
                        _ => model,
                    };
                    let path: syn::Expr = syn::parse_str(&model).expect("an identifier");
                    self.expr(&path, Some(ty))
                }
                _ => self.expr(arg, Some(ty)),
            };
            args.push(self.coerce(value, ty));
        }
        Some(UiEvent {
            span,
            bind,
            handler: UiHandler::Fn { handler, args },
            options,
            deferred,
        })
    }

    /// The event `on ..` names on `widget`: `on Ping::EVENT` the event
    /// struct `Ping` (one the module declares or the catalog describes),
    /// `on Widget::E` the event `E` of a described widget or component,
    /// and a bare `on E` the described event `E`, or the event `E` of
    /// `widget` itself (`on ValueChanged` on a `ProgressBar`).
    fn event_bind(
        &mut self,
        e: &EventHandlerIr,
        widget: WidgetOwner,
        span: Span,
    ) -> Option<UiBound> {
        let name = e.name.unraw().to_string();
        let found = match &e.qualifier {
            Some(event) if name == "EVENT" => {
                let ty = self.lower_ty(&syn::parse_quote!(#event));
                match ty {
                    Ty::Extern(x) => self.described_event(x.namespace, |d| {
                        matches!(d.payload, TyRef::Named(p)
                            if p.namespace == x.namespace && p.name == x.desc.name)
                    }),
                    Ty::Error => return None,
                    _ => return self.module_event_bind(event, span),
                }
            }
            Some(owner) => {
                let (ns, source) = match self.cx.res.lookup_name(
                    self.module,
                    &owner.unraw().to_string(),
                    crate::resolve_names::Ns::Type,
                ) {
                    Some(Res::Extern(ExternRes::Type(ns, ty))) => (ns, ty.name.to_owned()),
                    _ => (FRAMEWORK, owner.unraw().to_string()),
                };
                let full = format!("{source}{name}");
                self.described_event(ns, |d| d.name == full)
            }
            None => {
                let own=widget.native().and_then(|(ns,desc)| {
                    let full = format!("{}{name}",desc.name);
                    self.described_event(ns, |d| {
                        (d.name==name || d.name==full) &&
                        matches!(d.source,mirui_schema::api::EventSourceDesc::Widget(w) if w==desc.name)
                    })
                });
                own.or_else(|| {
                    self.described_event(FRAMEWORK, |d| {
                        d.name == name
                            && !matches!(d.source, mirui_schema::api::EventSourceDesc::Widget(_))
                    })
                })
                .or_else(|| {
                    if let Some(Res::Extern(ExternRes::Type(ns, ty))) =
                        self.cx
                            .res
                            .lookup_name(self.module, &name, crate::resolve_names::Ns::Type)
                    {
                        self.described_event(ns, |d| {
                            (d.name == name
                                || matches!(d.payload, TyRef::Named(p)
                                    if p.namespace == ns && p.name == ty.name))
                                && !matches!(
                                    d.source,
                                    mirui_schema::api::EventSourceDesc::Widget(_)
                                )
                        })
                    } else {
                        self.cx.catalog.descriptions().iter().find_map(|api| {
                            if api.namespace == FRAMEWORK {
                                return None;
                            }
                            self.described_event(api.namespace, |d| {
                                d.name == name
                                    && !matches!(
                                        d.source,
                                        mirui_schema::api::EventSourceDesc::Widget(_)
                                    )
                            })
                        })
                    }
                })
            }
        };
        let Some((bind, desc)) = found else {
            let shown = match &e.qualifier {
                Some(q) => format!("{q}::{name}"),
                None => name,
            };
            self.error(
                codes::UNRESOLVED_NAME,
                span,
                format!("no event `{shown}` in the API catalog"),
            );
            return None;
        };
        self.described_event_bind(e, bind, desc, span)
    }

    /// The described event matching `pick`, with its bind callable.
    fn described_event(
        &self,
        namespace: &str,
        mut pick: impl FnMut(&mirui_schema::api::EventDesc) -> bool,
    ) -> Option<(NativeRef, &'static mirui_schema::api::EventDesc)> {
        let entry = self.cx.catalog.find_callable(
            namespace,
            &mut |c| matches!(c, CallableRef::EventBind(desc) if pick(desc)),
        )?;
        let CallableRef::EventBind(desc) = entry.item else {
            return None;
        };
        Some((
            NativeRef {
                namespace: entry.namespace,
                id: entry.id?,
                item: entry.item,
            },
            desc,
        ))
    }

    /// `on E`: the described event `E`, its options and how its handler
    /// reads the payload.
    fn described_event_bind(
        &mut self,
        e: &EventHandlerIr,
        bind: NativeRef,
        desc: &'static mirui_schema::api::EventDesc,
        span: Span,
    ) -> Option<UiBound> {
        let name = e.name.to_string();
        let catalog = self.cx.catalog;
        // Native `on E` installs only entity-routed events (`EntityInstallRoute`),
        // not App-source or App-notification events.
        if matches!(desc.source, mirui_schema::api::EventSourceDesc::App)
            || matches!(desc.route, RouteKind::App)
        {
            self.error(
                codes::EVENT_NOT_INSTALLABLE,
                span,
                format!(
                    "event `{name}` is an app-level event and cannot be installed on a widget in `ui!`"
                ),
            );
            return None;
        }
        // Native `on E` installs a bubbling event only for a gesture
        // payload (`EntityInstallRoute for EntityBubble`).
        if desc.route == RouteKind::Bubble && !desc.gesture {
            self.error(
                codes::EVENT_NOT_INSTALLABLE,
                span,
                format!(
                    "event `{name}` bubbles but is not a gesture, so `on {name}` installs no handler"
                ),
            );
            return None;
        }
        // `on E(a, ..)` gives every option argument, as `.configure(..)`
        // takes them; `on E` keeps the default options.
        let mut options = Vec::new();
        if !e.options.is_empty() {
            if e.options.len() != desc.options.len() {
                self.error(
                    codes::WRONG_ARG_COUNT,
                    span,
                    format!(
                        "event `{name}` takes {} option argument(s), got {}",
                        desc.options.len(),
                        e.options.len()
                    ),
                );
                return None;
            }
            for (arg, param) in e.options.iter().zip(desc.options) {
                let ty = self.cx.ty_from_ref(&param.ty, span);
                let value = self.expr(arg, Some(&ty));
                options.push(self.coerce(value, &ty));
            }
        }
        let payload = catalog
            .find_callable(
                bind.namespace,
                &mut |c| matches!(c, CallableRef::EventPayload(d) if d.name == desc.name),
            )
            .and_then(|entry| {
                Some(mk(
                    ExprKind::Call {
                        callee: Callee::Native {
                            namespace: entry.namespace,
                            id: entry.id?,
                            item: entry.item,
                        },
                        args: Vec::new(),
                    },
                    self.cx.ty_from_ref(&desc.payload, span),
                    span,
                ))
            });
        Some(UiBound {
            bind: UiBind::Native(bind),
            options,
            payload,
            // A bubbling or input-fallback event's handler decides it: `()` or
            // `true` consumes it, `false` lets it go on, as a native callback's
            // result does.
            consumable: matches!(desc.route, RouteKind::Bubble | RouteKind::InputFallback),
        })
    }

    /// `on Ping::EVENT`: the module's `#[event]` struct `Ping`, a
    /// notification whose handler reads the payload's slots.
    fn module_event_bind(&mut self, event: &syn::Ident, span: Span) -> Option<UiBound> {
        let ty = self.lower_ty(&syn::parse_quote!(#event));
        let adt = match ty {
            Ty::Adt(adt) => adt,
            // Reported where the type failed to resolve.
            Ty::Error => return None,
            _ => {
                self.error(
                    codes::UNRESOLVED_NAME,
                    span,
                    format!("`{event}` is not an `#[event]` struct of this module"),
                );
                return None;
            }
        };
        if !self.cx.def(adt).attrs.event {
            self.error(
                codes::UNRESOLVED_NAME,
                span,
                format!("`{event}` is not an `#[event]` struct of this module"),
            );
            return None;
        }
        Some(UiBound {
            bind: UiBind::Module(adt),
            options: Vec::new(),
            payload: Some(mk(ExprKind::ModuleEvent(adt), Ty::Adt(adt), span)),
            consumable: false,
        })
    }

    /// The body of an inline event closure, checked in the compose with
    /// its own result and labels; its parameter borrows the event's
    /// `payload`, read when the handler runs. A `consumable` event's body
    /// may be a `bool` deciding it.
    fn ui_inline(
        &mut self,
        c: &syn::ExprClosure,
        payload: Option<Expr>,
        consumable: bool,
        span: Span,
    ) -> Option<(Expr, bool)> {
        let role_closure = c.inputs.iter().any(|p| matches!(p, syn::Pat::Type(_)));
        let plain_param = if role_closure {
            None
        } else {
            match c.inputs.first() {
                Some(syn::Pat::Ident(pi)) => {
                    let pspan = self.span(pi);
                    let Some(read) = payload.clone() else {
                        self.error(
                            codes::UNRESOLVED_NAME,
                            pspan,
                            "the event's payload is missing from the API catalog",
                        );
                        return None;
                    };
                    Some((pi, read, pspan))
                }
                _ => None,
            }
        };
        let ret = if consumable {
            self.vars.general()
        } else {
            Ty::Unit
        };
        let saved_ret = std::mem::replace(&mut self.ret_ty, ret.clone());
        let saved_labels = std::mem::take(&mut self.labels);
        let saved_inline_commands = std::mem::replace(&mut self.inline_commands, true);
        let saved_used_commands = std::mem::replace(&mut self.used_inline_commands, false);
        let saved_commands = std::mem::take(&mut self.commands);
        let saved_queries = std::mem::take(&mut self.queries);
        let saved_resources = std::mem::take(&mut self.resources);
        self.scopes.push(Vec::new());
        let mut stmts = Vec::new();
        if let Some((pi, read, pspan)) = plain_param {
            let ty = read.ty.clone();
            let value = self.new_local("<payload>", ty.clone(), false, pspan);
            stmts.push(let_local(value, read, pspan));
            let rty = Ty::Ref(false, Box::new(ty.clone()));
            let borrow = mk(
                ExprKind::Ref(false, Box::new(mk(ExprKind::Local(value), ty, pspan))),
                rty.clone(),
                pspan,
            );
            let name = pi.ident.to_string();
            let param = self.new_local(&name, rty, pi.mutability.is_some(), pspan);
            stmts.push(let_local(param, borrow, pspan));
            self.bind_name(&name, param);
        } else if role_closure {
            let mut scheduled = syn::punctuated::Punctuated::<syn::FnArg, syn::Token![,]>::new();
            let mut role_events = Vec::new();
            let mut role_entities = Vec::new();
            for input in &c.inputs {
                let syn::Pat::Type(pt) = input else {
                    continue;
                };
                match parse_role_type(&pt.ty) {
                    Ok(ComposeParamKind::Event(_)) => role_events.push(pt),
                    Ok(ComposeParamKind::Entity) => role_entities.push(pt),
                    Ok(ComposeParamKind::Commands) => {
                        self.used_inline_commands = true;
                        scheduled.push(syn::FnArg::Typed(pt.clone()));
                    }
                    Ok(
                        ComposeParamKind::Query(_)
                        | ComposeParamKind::ResourceRead(_)
                        | ComposeParamKind::ResourceMut(_)
                        | ComposeParamKind::ResourceOptional(_),
                    ) => scheduled.push(syn::FnArg::Typed(pt.clone())),
                    _ => {}
                }
            }
            stmts.extend(self.bind_system_params(&scheduled));
            for pt in role_events {
                let pspan = self.span(&pt.pat);
                if let Some(read) = payload.clone() {
                    let ty = read.ty.clone();
                    let value = self.new_local("<payload>", ty.clone(), false, pspan);
                    stmts.push(let_local(value, read, pspan));
                    let rty = Ty::Ref(false, Box::new(ty.clone()));
                    let borrow = mk(
                        ExprKind::Ref(false, Box::new(mk(ExprKind::Local(value), ty, pspan))),
                        rty.clone(),
                        pspan,
                    );
                    let pat = self.pat(&pt.pat, &rty);
                    stmts.push(Stmt::Let {
                        pat,
                        init: Some(borrow),
                        otherwise: None,
                    });
                } else {
                    self.error(
                        codes::UNRESOLVED_NAME,
                        pspan,
                        "the event's payload is missing from the API catalog",
                    );
                }
            }
            for pt in role_entities {
                let pspan = self.span(&pt.pat);
                if let Some(entity_ty) = self.entity_ty(pspan) {
                    let read = mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("event::self_entity".into()),
                            args: Vec::new(),
                        },
                        entity_ty.clone(),
                        pspan,
                    );
                    let pat = self.pat(&pt.pat, &entity_ty);
                    stmts.push(Stmt::Let {
                        pat,
                        init: Some(read),
                        otherwise: None,
                    });
                }
            }
        }
        let body = self.expr(&c.body, Some(&ret));
        let mut body = self.coerce(body, &ret);
        let ret = match self.shallow(&ret) {
            Ty::Bool => Ty::Bool,
            Ty::Extern(x) if consumable && x.desc.name == "BubbleControl" => {
                let prevent_idx = match x.desc.kind {
                    mirui_schema::api::TypeKind::Enum { variants } => variants
                        .iter()
                        .position(|v| v.name == "Prevent")
                        .unwrap_or(0)
                        as u32,
                    _ => 0,
                };
                rewrite_bubble_returns(&mut body, x, prevent_idx);
                body = bubble_is_prevent(body, x, prevent_idx);
                Ty::Bool
            }
            _ => Ty::Unit,
        };
        let body = self.coerce(body, &ret);
        self.scopes.pop();
        let deferred = self.used_inline_commands;
        self.resources = saved_resources;
        self.queries = saved_queries;
        self.commands = saved_commands;
        self.used_inline_commands = saved_used_commands;
        self.inline_commands = saved_inline_commands;
        self.labels = saved_labels;
        self.ret_ty = saved_ret;
        Some((
            mk(
                ExprKind::Block(Block {
                    stmts,
                    tail: Some(Box::new(body)),
                }),
                ret,
                span,
            ),
            deferred,
        ))
    }

    /// An attribute value as the prop type `ty`, converted as `ui!` does
    /// with `Into::into`: through a described `From` impl of the prop type,
    /// and from `&str` to `String`.
    fn ui_value(&mut self, value: &syn::Expr, ty: &Ty) -> Expr {
        let e = self.expr(value, None);
        self.ui_value_of(e, ty)
    }

    /// [`Self::ui_value`] of a value already lowered.
    fn ui_value_of(&mut self, e: Expr, ty: &Ty) -> Expr {
        let found = self.shallow(&e.ty);
        let target = self.shallow(ty);
        if target == Ty::String && matches!(&found, Ty::Ref(_, inner) if **inner == Ty::Str) {
            if let Some(text) = super::expr::literal_text(&e) {
                return mk(
                    ExprKind::Lit(crate::thir::Lit::Str(text.into())),
                    Ty::String,
                    e.span,
                );
            }
            let span = e.span;
            let v = self.fresh_ident("text");
            let body: syn::Expr = syn::parse_quote!(#v.to_string());
            return self.with_bindings(vec![(v, e, false)], &body, Some(ty), span);
        }
        // `Option<T>` from a value converting into `T` (`Color` into
        // `Option<ThemedColor>`): the framework's `From` impls wrap it.
        if let Ty::Option(inner) = &target
            && matches!(**inner, Ty::Extern(_))
            && !matches!(found, Ty::Option(_) | Ty::Error)
        {
            let span = e.span;
            let inner = self.ui_value_of(e, inner);
            let v = self.fresh_ident("some");
            let body: syn::Expr = syn::parse_quote!(Some(#v));
            return self.with_bindings(vec![(v, inner, false)], &body, Some(ty), span);
        }
        // `(x, y)` into a `TransformPair`, `DimensionPair`, or `Padding` uses
        // its generic 2-tuple `From`, lowered through its typed constructor.
        if let Ty::Extern(x) = &target
            && matches!(&found, Ty::Tuple(ts) if ts.len() == 2)
        {
            let ctor: Option<syn::Expr> = match x.desc.name {
                "TransformPair" => Some(syn::parse_quote!(
                    ::mirui::ui::property::prop::TransformPair::new
                )),
                "DimensionPair" => Some(syn::parse_quote!(
                    ::mirui::ui::property::prop::DimensionPair::new
                )),
                "Padding" => Some(syn::parse_quote!(::mirui::ui::layout::Padding::hv)),
                _ => None,
            };
            if let Some(ctor) = ctor {
                let span = e.span;
                let v = self.fresh_ident("pair");
                let body: syn::Expr = syn::parse_quote!(#ctor(#v.0, #v.1));
                return self.with_bindings(vec![(v, e, false)], &body, Some(ty), span);
            }
        }
        // `[Track; N]` or `&[Track]` into `GridColumns` uses
        // `GridColumns::from_tracks(...)` (inline zero-alloc up to 8 tracks).
        if let Ty::Extern(x) = &target
            && x.desc.name == "GridColumns"
            && (matches!(&found, Ty::Array(..))
                || matches!(&found, Ty::Ref(false, inner) if matches!(**inner, Ty::Array(..) | Ty::Slice(_))))
        {
            let span = e.span;
            let v = self.fresh_ident("tracks");
            let body: syn::Expr = if matches!(&found, Ty::Array(..)) {
                syn::parse_quote!(::mirui::ui::layout::GridColumns::from_tracks(&#v))
            } else {
                syn::parse_quote!(::mirui::ui::layout::GridColumns::from_tracks(#v))
            };
            return self.with_bindings(vec![(v, e, false)], &body, Some(ty), span);
        }
        if let Ty::Extern(x) = &target
            && found != target
        {
            let span = e.span;
            // A `&'static str` the native expansion converts borrowed goes
            // through `String` when only that impl is described: a VM
            // string does not outlive the call.
            let str_ref = |t: &Ty| matches!(t, Ty::Ref(_, inner) if **inner == Ty::Str);
            if str_ref(&found) {
                let impls = self.described_from(x, span);
                if !impls.iter().any(|(_, src)| str_ref(src))
                    && impls.iter().any(|(_, src)| *src == Ty::String)
                {
                    let v = self.fresh_ident("text");
                    let body: syn::Expr = syn::parse_quote!(#v.to_string());
                    let owned =
                        self.with_bindings(vec![(v, e, false)], &body, Some(&Ty::String), span);
                    return self.described_into(owned, x, span);
                }
            }
            return self.described_into(e, x, span);
        }
        self.coerce(e, ty)
    }
}

/// Whether the typed lowering applies attribute `a` of widget `w` as the
/// native expansion does.
fn lowers(w: &WidgetNodeIr, a: &Authored<'_>, is_local_comp: bool) -> bool {
    use mirui_schema::style::StyleTarget;
    match (&a.binding, &a.class) {
        (Binding::Static, Class::Style(spec)) => match spec.target {
            StyleTarget::Layout | StyleTarget::Common => true,
            StyleTarget::Button => has_label(w),
            StyleTarget::Text => false,
        },
        (Binding::Static, Class::ComponentSetter | Class::Capacity { preedit: true }) => {
            component_widget(w)
        }
        (Binding::Static, Class::Field) if is_local_comp || described_widget(w) => true,
        (Binding::Static, Class::Field) => {
            has_label(w)
                || component_widget(w)
                || (w.name == "PageView" && (a.name == "page" || a.name == "transition"))
                || (w.name == "NavigationStack" && (a.name == "path" || a.name == "transition"))
        }
        (
            Binding::Static,
            Class::Id
            | Class::PrimaryText
            | Class::Frame { .. }
            | Class::Inset { .. }
            | Class::AspectRatio
            | Class::GridColumns
            | Class::GridRowHeight
            | Class::ColSpan
            | Class::Gap
            | Class::Border { .. }
            | Class::OutlineShorthand { .. }
            | Class::Outline(_)
            | Class::Capacity { preedit: false }
            | Class::Paragraph
            | Class::ParagraphPart(_)
            | Class::TextPath
            | Class::Property(_),
        ) => true,
        (
            Binding::Static | Binding::Reactive,
            Class::Preset | Class::Classes | Class::Transform(_),
        ) => true,
        (Binding::Reactive, Class::Bound(_) | Class::BoundField) => true,
        (
            Binding::Responsive,
            Class::Responsive(..) | Class::ResponsivePreset(_) | Class::ResponsiveClasses(_),
        ) => true,
        _ => false,
    }
}

/// `let name = animated!(..);` in a compose body: the name and the macro.
fn animated_let(stmt: &syn::Stmt) -> Option<(String, &syn::Macro)> {
    let syn::Stmt::Local(local) = stmt else {
        return None;
    };
    let syn::Pat::Ident(pi) = &local.pat else {
        return None;
    };
    let init = local.init.as_ref().filter(|i| i.diverge.is_none())?;
    let syn::Expr::Macro(m) = init.expr.as_ref() else {
        return None;
    };
    let last = m.mac.path.segments.last()?;
    (last.ident == "animated" && pi.subpat.is_none() && pi.by_ref.is_none())
        .then(|| (pi.ident.unraw().to_string(), &m.mac))
}

impl FnCx<'_, '_> {
    /// `tokens` with each `v.get()` of an animated local `v` read through
    /// `__mirui_animated_get!(v)`; any other use of `v` is reported, as
    /// native code has an `AnimatedValue` there.
    fn animated_reads(
        &mut self,
        tokens: proc_macro2::TokenStream,
        names: &BTreeSet<String>,
    ) -> proc_macro2::TokenStream {
        use proc_macro2::Delimiter;
        if names.is_empty() {
            return tokens;
        }
        let tts: Vec<TokenTree> = tokens.into_iter().collect();
        let mut out: Vec<TokenTree> = Vec::with_capacity(tts.len());
        let punct = |t: Option<&TokenTree>, c: char| matches!(t, Some(TokenTree::Punct(p)) if p.as_char() == c);
        let mut i = 0;
        while i < tts.len() {
            match &tts[i] {
                TokenTree::Group(g) => {
                    let mut group =
                        Group::new(g.delimiter(), self.animated_reads(g.stream(), names));
                    group.set_span(g.span());
                    out.push(TokenTree::Group(group));
                }
                TokenTree::Ident(name)
                    if names.contains(&name.to_string())
                        && !punct(out.last(), '.')
                        && !(punct(out.last(), ':') && punct(out.iter().rev().nth(1), ':')) =>
                {
                    let read = punct(tts.get(i + 1), '.')
                        && matches!(tts.get(i + 2), Some(TokenTree::Ident(m)) if m == "get")
                        && matches!(tts.get(i + 3), Some(TokenTree::Group(g))
                            if g.delimiter() == Delimiter::Parenthesis && g.stream().is_empty());
                    let bare_reactive = punct(out.last(), '$')
                        && match tts.get(i + 1) {
                            None => true,
                            Some(TokenTree::Punct(p)) => p.as_char() == ',' || p.as_char() == ';',
                            Some(TokenTree::Group(g)) => g.delimiter() == Delimiter::Brace,
                            _ => false,
                        };
                    if read {
                        let sp = name.span();
                        out.extend(quote::quote_spanned!(sp=> __mirui_animated_get!(#name)));
                        i += 4;
                        continue;
                    }
                    if bare_reactive {
                        let sp = name.span();
                        out.extend(quote::quote_spanned!(sp=> __mirui_animated_get!(#name)));
                        i += 1;
                        continue;
                    }
                    let at = Span::of(self.file, name.span());
                    self.push_diag(
                        Diagnostic::error(
                            codes::TYPE_MISMATCH,
                            at,
                            format!("`{name}` is an `AnimatedValue`, not the value it presents"),
                        )
                        .help(format!("read the moving value with `{name}.get()`")),
                    );
                    out.push(tts[i].clone());
                }
                other => out.push(other.clone()),
            }
            i += 1;
        }
        out.into_iter().collect()
    }
}

/// The text a `Text` value shows, as a `&str`: `"{}", args` text reaches
/// here as `format_args!(..)` (in a block), formatted as written.
fn formatted(value: &syn::Expr) -> syn::Expr {
    let mut inner = value;
    loop {
        match inner {
            syn::Expr::Block(b) if b.block.stmts.len() == 1 => match &b.block.stmts[0] {
                syn::Stmt::Expr(e, None) => inner = e,
                syn::Stmt::Macro(m) if m.semi_token.is_none() => {
                    let mac = &m.mac;
                    if mac.path.is_ident("format_args") || mac.path.is_ident("format") {
                        let tokens = &mac.tokens;
                        return syn::parse_quote!(format!(#tokens).as_str());
                    }
                    break;
                }
                _ => break,
            },
            syn::Expr::Paren(p) => inner = &p.expr,
            syn::Expr::Macro(m)
                if m.mac.path.is_ident("format_args") || m.mac.path.is_ident("format") =>
            {
                let tokens = &m.mac.tokens;
                return syn::parse_quote!(format!(#tokens).as_str());
            }
            _ => break,
        }
    }
    syn::parse_quote!(format!("{}", #inner).as_str())
}

/// Convert a `BubbleControl` value to the VM's consumable event `bool`
/// decision (`BubbleControl::Prevent` -> `true`, `BubbleControl::Allow` -> `false`).
fn bubble_is_prevent(expr: Expr, bubble: crate::thir::ExternTy, prevent_idx: u32) -> Expr {
    let span = expr.span;
    let prevent = mk(
        ExprKind::Adt {
            ty: Ty::Extern(bubble),
            variant: prevent_idx,
            fields: Vec::new(),
        },
        Ty::Extern(bubble),
        span,
    );
    mk(
        ExprKind::Binary(crate::thir::BinOp::Eq, Box::new(expr), Box::new(prevent)),
        Ty::Bool,
        span,
    )
}

/// Convert early `return <BubbleControl>` statements inside an inline event
/// closure to `return <bool>` so early returns match the VM's `bool` ABI.
fn rewrite_bubble_returns(expr: &mut Expr, bubble: crate::thir::ExternTy, prevent_idx: u32) {
    match &mut expr.kind {
        ExprKind::Return(Some(val)) => {
            rewrite_bubble_returns(val, bubble, prevent_idx);
            let span = val.span;
            let taken = std::mem::replace(val.as_mut(), err_expr(span));
            *val.as_mut() = bubble_is_prevent(taken, bubble, prevent_idx);
        }
        ExprKind::Block(b) => {
            for s in &mut b.stmts {
                match s {
                    Stmt::Expr(e) => rewrite_bubble_returns(e, bubble, prevent_idx),
                    Stmt::Let {
                        init, otherwise, ..
                    } => {
                        if let Some(e) = init {
                            rewrite_bubble_returns(e, bubble, prevent_idx);
                        }
                        if let Some(e) = otherwise {
                            rewrite_bubble_returns(e, bubble, prevent_idx);
                        }
                    }
                }
            }
            if let Some(t) = &mut b.tail {
                rewrite_bubble_returns(t, bubble, prevent_idx);
            }
        }
        ExprKind::If {
            cond,
            then,
            otherwise,
        } => {
            rewrite_bubble_returns(cond, bubble, prevent_idx);
            rewrite_bubble_returns(then, bubble, prevent_idx);
            if let Some(o) = otherwise {
                rewrite_bubble_returns(o, bubble, prevent_idx);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            rewrite_bubble_returns(scrutinee, bubble, prevent_idx);
            for arm in arms {
                if let Some(g) = &mut arm.guard {
                    rewrite_bubble_returns(g, bubble, prevent_idx);
                }
                rewrite_bubble_returns(&mut arm.body, bubble, prevent_idx);
            }
        }
        ExprKind::Loop { body, .. } | ExprKind::Query { body, .. } => {
            rewrite_bubble_returns(body, bubble, prevent_idx);
        }
        ExprKind::Break { value: Some(v), .. }
        | ExprKind::Unary(_, v)
        | ExprKind::Cast(v)
        | ExprKind::Deref(v)
        | ExprKind::Ref(_, v)
        | ExprKind::Unsize(v)
        | ExprKind::Field(v, _)
        | ExprKind::VariantIndex(v)
        | ExprKind::Len(v)
        | ExprKind::Repeat(v, _)
        | ExprKind::LangVariant { value: Some(v), .. }
        | ExprKind::Trap(_, Some(v)) => rewrite_bubble_returns(v, bubble, prevent_idx),
        ExprKind::Binary(_, a, b)
        | ExprKind::Logic(_, a, b)
        | ExprKind::Assign(a, b)
        | ExprKind::AssignOp(_, a, b)
        | ExprKind::Index(a, b)
        | ExprKind::VecRepeat(a, b) => {
            rewrite_bubble_returns(a, bubble, prevent_idx);
            rewrite_bubble_returns(b, bubble, prevent_idx);
        }
        ExprKind::SubSlice {
            base, start, end, ..
        } => {
            rewrite_bubble_returns(base, bubble, prevent_idx);
            if let Some(s) = start {
                rewrite_bubble_returns(s, bubble, prevent_idx);
            }
            if let Some(e) = end {
                rewrite_bubble_returns(e, bubble, prevent_idx);
            }
        }
        ExprKind::Call { callee, args } => {
            if let Callee::Indirect(f) = callee {
                rewrite_bubble_returns(f, bubble, prevent_idx);
            }
            for a in args {
                rewrite_bubble_returns(a, bubble, prevent_idx);
            }
        }
        ExprKind::Adt { fields: xs, .. }
        | ExprKind::Tuple(xs)
        | ExprKind::Array(xs)
        | ExprKind::VecLit(xs) => {
            for x in xs {
                rewrite_bubble_returns(x, bubble, prevent_idx);
            }
        }
        _ => {}
    }
}

/// Whether `e` is an `on CreatePage(...)` binding (inline closure or named
/// `handler::callback(...)`).
fn is_create_page_event(e: &EventHandlerIr) -> bool {
    e.qualifier.is_none() && e.name == "CreatePage" && e.options.is_empty()
}

/// `handler` of `handler::callback(..)` (including module-qualified paths like
/// `super::handler::callback(..)`).
fn handler_path(callback: &syn::Expr) -> Option<syn::Path> {
    let syn::Expr::Call(call) = callback else {
        return None;
    };
    let syn::Expr::Path(func) = call.func.as_ref() else {
        return None;
    };
    let mut path = func.path.clone();
    if path.segments.len() >= 2 && path.segments.last().is_some_and(|s| s.ident == "callback") {
        path.segments.pop();
        path.segments.pop_punct();
    }
    (!path.segments.is_empty()).then_some(path)
}

/// The event an `on` binding names, as its handler takes it.
struct UiBound {
    bind: UiBind,
    options: Vec<Expr>,
    /// Reads the payload of the event being handled.
    payload: Option<Expr>,
    /// A bubbling event, which the handler's result decides.
    consumable: bool,
}

/// `let <local> = init;`
fn let_local(local: LocalId, init: Expr, span: Span) -> Stmt {
    Stmt::Let {
        pat: Pat {
            kind: PatKind::Binding {
                local,
                by_ref: None,
                sub: None,
            },
            ty: init.ty.clone(),
            span,
        },
        init: Some(init),
        otherwise: None,
    }
}

/// The namespace of the framework's construction steps.
const FRAMEWORK: &str = "mirui";

/// One argument of a construction step.
enum StepArg<'a> {
    /// The node the widget is attached to.
    Parent,
    /// The widget.
    Widget,
    /// An attribute value, converted to the parameter as the native
    /// expansion converts it with `Into::into`.
    Into(&'a syn::Expr),
    /// A value as the native expansion spells it, of the parameter's type.
    Value(Box<syn::Expr>),
    /// A value already typed as the parameter.
    Typed(Expr),
    /// A value already lowered, converted as [`StepArg::Into`] converts.
    Lowered(Expr),
}

/// Whether `w` is a text widget (`Text`), built with its `Text` inserted.
fn text_widget(w: &WidgetNodeIr) -> bool {
    mirui_schema::widget::widget_by_name(&w.name.to_string())
        .is_some_and(mirui_schema::widget::WidgetDescriptor::is_content_widget)
}

/// Whether `w` shows text (`Text`, `Button`), in a `Text` of its own or a
/// label beside its component.
fn holds_text(w: &WidgetNodeIr) -> bool {
    mirui_schema::widget::widget_by_name(&w.name.to_string())
        .is_some_and(|desc| desc.default_paragraph().is_some())
}

/// A `class:` list of string literals (`["a", "b"]` or `&["a", "b"]`) as
/// a borrow of a constant slice, the `ClassList` source the catalog
/// describes; native `From<[&str; N]>` builds an equal list.
fn static_class_names(value: &syn::Expr) -> Option<syn::Expr> {
    let array = match value {
        syn::Expr::Array(a) => a,
        syn::Expr::Reference(r) if r.mutability.is_none() => match r.expr.as_ref() {
            syn::Expr::Array(a) => a,
            _ => return None,
        },
        _ => return None,
    };
    let literals = array.elems.iter().all(|e| {
        matches!(
            e,
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(_),
                ..
            })
        )
    });
    literals.then(|| {
        syn::parse_quote!({
            let __mirui_classes: &'static [&'static str] = &#array;
            __mirui_classes
        })
    })
}

/// Whether `w` shows its text in a label beside its component (`Button`).
fn labelled(w: &WidgetNodeIr) -> bool {
    mirui_schema::widget::widget_by_name(&w.name.to_string())
        .is_some_and(mirui_schema::widget::WidgetDescriptor::has_label)
}

/// The widget type the style calls of `w` are made for: `text` or
/// `button` for a widget showing text, `common` otherwise.
fn style_kind(w: &WidgetNodeIr) -> &'static str {
    if labelled(w) {
        "button"
    } else if text_widget(w) {
        "text"
    } else {
        "common"
    }
}

/// A value no read can change: a literal or a name.
fn stable(e: &syn::Expr) -> bool {
    match e {
        syn::Expr::Lit(_) | syn::Expr::Path(_) => true,
        syn::Expr::Unary(u) if matches!(u.op, syn::UnOp::Neg(_)) => stable(&u.expr),
        syn::Expr::Paren(p) => stable(&p.expr),
        syn::Expr::Group(g) => stable(&g.expr),
        _ => false,
    }
}

/// An integer literal, negated or not.
fn literal_int(e: &syn::Expr) -> bool {
    match e {
        syn::Expr::Lit(l) => matches!(l.lit, syn::Lit::Int(_)),
        syn::Expr::Unary(u) if matches!(u.op, syn::UnOp::Neg(_)) => literal_int(&u.expr),
        syn::Expr::Paren(p) => literal_int(&p.expr),
        syn::Expr::Group(g) => literal_int(&g.expr),
        _ => false,
    }
}

/// Where `nodes`, the body of a walk, holds rows of their own or a `$
/// match` arm built from its bindings, which replace their roots when they
/// change: the iterable or scrutinee.
fn replacing_roots(nodes: &[UiNodeIr]) -> Option<&syn::Expr> {
    nodes.iter().find_map(|node| match node {
        UiNodeIr::Walk(w) if w.reactive => Some(&w.iterable),
        UiNodeIr::Walk(w) => replacing_roots(&w.body),
        UiNodeIr::Match(m)
            if m.reactive
                && m.arms
                    .iter()
                    .any(|a| crate::hir::compose::pattern_binds(&a.pat)) =>
        {
            Some(&m.scrutinee)
        }
        UiNodeIr::Match(m) => m.arms.iter().find_map(|a| replacing_roots(&a.body)),
        UiNodeIr::If(i) => i.branches.iter().find_map(|b| replacing_roots(&b.body)),
        UiNodeIr::Niche(n) => replacing_roots(&n.body),
        UiNodeIr::Widget(_) | UiNodeIr::Compose(_) | UiNodeIr::CodeBlock(_) => None,
    })
}

/// The `prop!` parameters of a `#[compose]`.
pub(super) fn prop_params(sig: &syn::Signature) -> BTreeSet<String> {
    sig.inputs
        .iter()
        .filter_map(|input| match input {
            syn::FnArg::Typed(pt) => match (pt.pat.as_ref(), parse_role_type(&pt.ty)) {
                (syn::Pat::Ident(name), Ok(ComposeParamKind::Prop(_))) => {
                    Some(name.ident.to_string())
                }
                _ => None,
            },
            syn::FnArg::Receiver(_) => None,
        })
        .collect()
}

/// `tokens` with each `param.route()` read as `(&__mirui_route)`.
fn route_reads(tokens: TokenStream, param: &syn::Ident) -> TokenStream {
    let tts: Vec<TokenTree> = tokens.into_iter().collect();
    if shadows_closure_param(&tts, param) {
        return tts.into_iter().collect();
    }
    let mut out: Vec<TokenTree> = Vec::with_capacity(tts.len());
    let mut i = 0;
    while i < tts.len() {
        match &tts[i] {
            TokenTree::Group(g) => {
                let mut group = Group::new(g.delimiter(), route_reads(g.stream(), param));
                group.set_span(g.span());
                out.push(TokenTree::Group(group));
            }
            TokenTree::Ident(name) if name == param && route_call(&tts[i + 1..]) => {
                let span = name.span();
                let read: TokenStream = quote::quote_spanned!(span=> (&__mirui_route));
                out.extend(read);
                i += 3;
            }
            other => out.push(other.clone()),
        }
        i += 1;
    }
    out.into_iter().collect()
}

fn literal_id(w: &WidgetNodeIr) -> Option<&syn::LitStr> {
    w.attrs.iter().find_map(|a| match &a.value {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(s),
            ..
        }) if !a.reactive && a.name_str().as_deref() == Some("id") => Some(s),
        _ => None,
    })
}

/// For each of `nodes`, the key it is reserved under: its literal `id:`
/// when an earlier sibling looks that up with `id(..)`.
fn reserved_widgets(nodes: &[UiNodeIr]) -> Vec<Option<String>> {
    nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            let UiNodeIr::Widget(w) = node else {
                return None;
            };
            let key = literal_id(w)?.value();
            nodes[..index]
                .iter()
                .any(|n| looks_up(n, &key))
                .then_some(key)
        })
        .collect()
}

/// Whether `node` looks `key` up with `id(..)` where the native expansion
/// collects lookups: attribute values, presence and `animate:` entries,
/// `[..]` lists and compose arguments, in it or its children.
fn looks_up(node: &UiNodeIr, key: &str) -> bool {
    struct Finder<'k> {
        key: &'k str,
        found: bool,
    }
    impl<'ast> syn::visit::Visit<'ast> for Finder<'_> {
        fn visit_expr_call(&mut self, c: &'ast syn::ExprCall) {
            if let syn::Expr::Path(p) = c.func.as_ref()
                && p.qself.is_none()
                && p.path.is_ident("id")
                && c.args.len() == 1
                && let Some(found) = crate::visit_id::extract_id_arg(&c.args[0])
            {
                self.found |= found == self.key;
                return;
            }
            syn::visit::visit_expr_call(self, c);
        }
    }
    let in_exprs = |exprs: &mut dyn Iterator<Item = &syn::Expr>| {
        let mut finder = Finder { key, found: false };
        for e in exprs {
            syn::visit::Visit::visit_expr(&mut finder, e);
        }
        finder.found
    };
    let in_body = |body: &[UiNodeIr]| body.iter().any(|n| looks_up(n, key));
    match node {
        UiNodeIr::Widget(w) => {
            in_exprs(
                &mut w
                    .attrs
                    .iter()
                    .map(|a| &a.value)
                    .chain(w.enter.iter())
                    .chain(w.exit.iter())
                    .chain(w.transitions.iter().map(|t| &t.value))
                    .chain(w.enchants.iter()),
            ) || in_body(&w.children)
        }
        UiNodeIr::Compose(c) => in_exprs(&mut c.args.iter().map(|a| &a.expr)),
        UiNodeIr::Walk(w) => in_body(&w.body),
        UiNodeIr::If(i) => i.branches.iter().any(|b| in_body(&b.body)),
        UiNodeIr::Match(m) => m.arms.iter().any(|a| in_body(&a.body)),
        UiNodeIr::Niche(n) => in_body(&n.body),
        UiNodeIr::CodeBlock(_) => false,
    }
}
