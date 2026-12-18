//! Body lowering: `syn` expressions to typed THIR.

use proc_macro2::Ident;
use quote::format_ident;
use syn::ext::IdentExt;
use syn::spanned::Spanned;

use super::unify::Vars;
use super::{Cx, FnSig};
use crate::diag::{Code, Diagnostic, FileId, Span, codes};
use crate::hir::{DefId, DefKind, ItemNode};
use crate::resolve_names::{ExternRes, Lang, Ns, Res};
use crate::thir::*;

#[derive(Clone, Debug)]
pub(crate) struct LabelScope {
    /// User label (`'outer`), if any.
    pub name: Option<String>,
    pub break_label: LabelId,
    /// `None` for labeled blocks.
    pub continue_label: Option<LabelId>,
    /// Type of `break value` (`None` for `while` / `for`, which break with `()`).
    pub break_ty: Option<Ty>,
    pub has_break: bool,
}

pub(crate) struct FnCx<'c, 'a> {
    pub cx: &'c mut Cx<'a>,
    pub module: DefId,
    pub file: FileId,
    pub self_ty: Option<Ty>,
    pub vars: Vars,
    pub locals: Vec<LocalDecl>,
    pub scopes: Vec<Vec<(String, LocalId)>>,
    pub ret_ty: Ty,
    pub labels: Vec<LabelScope>,
    pub next_label: u32,
    pub tmp: u32,
    pub in_const: bool,
    /// Lowering the builder calls a `style!` expansion makes: in a
    /// constant they stand for the `'static` lists native `style!` builds.
    pub style_builders: bool,
    /// Named presets in a reactive style expression are immutable module values.
    pub in_style_binding: bool,
    /// The first argument of the native call being lowered, typed before
    /// its instantiation was chosen ([`FnCx::instantiated_call`]).
    pub pending_arg: Option<Expr>,
    /// The variable a `.update(..)` call being lowered is called on.
    pub update_receiver: Option<String>,
    /// The `ui!(compose ..)` instances whose templates are being expanded,
    /// innermost last.
    pub niche_frames: Vec<super::ui::NicheFrame>,
    /// Whether `ui_nodes` is currently lowering the template body of a
    /// `ui!(compose ..)` declaration (where `@@slot` declarations are valid).
    pub in_niche_template: bool,
    /// The `#[compose]` calls expanded in place, innermost last, with the
    /// `prop!` parameters each was given a live value for.
    pub inlined_composes: Vec<(DefId, std::collections::BTreeSet<String>)>,
    /// The `prop!` parameters of the `#[compose]` or niche template being
    /// lowered: a bare `$ p` reads `p` directly while any other bare `$ path`
    /// calls `path.get()`, as native `ui!` does.
    pub compose_props: std::collections::BTreeSet<String>,
    /// Bindings of the first alternative of each enclosing or-pattern; the
    /// other alternatives bind the same locals.
    pub or_binds: Vec<Vec<(String, LocalId)>>,
    /// Immutable locals declared without an initialiser (`let a;`) and the
    /// loop depth of their declaration: assigned there, not in a loop.
    pub deferred: Vec<(LocalId, usize)>,
    /// Steps a jump out of a scope runs first (the removal of a drained
    /// range), with the number of loop labels outside that scope.
    pub exit_cleanups: Vec<(syn::Expr, usize)>,
    /// Steps the iterator chain being expanded runs once its loops end.
    pub iter_post: proc_macro2::TokenStream,
    /// Calls of generic functions, instantiated once their type arguments
    /// are inferred: callee `FnId(PENDING + i)` stands for entry `i`.
    pub generic_calls: Vec<(DefId, Option<Ty>, Vec<Ty>, Vec<Option<super::RowParam>>)>,
    /// Integer literals to range-check after inference: (span, value, type).
    pub int_lits: Vec<(Span, i128, Ty)>,
    /// Types filling erased type parameters of native calls, checked to be
    /// plain once inferred: (span, type, callee name).
    pub erased_fills: Vec<(Span, Ty, &'static str)>,
    /// The source types of `x.into()` calls whose target was not known
    /// yet: callee `Intrinsic("__into#i")` stands for entry `i`, converted
    /// once the body's inference gives the target.
    pub pending_intos: Vec<Ty>,
    /// Closure arguments of native calls, lifted into functions.
    pub closures: Vec<super::closure::PendingClosure>,
    /// `query!` parameters of a `#[system]`, by name.
    pub queries: Vec<(String, super::system::QueryBinding)>,
    /// Lowering the `let` statements of a `#[compose]`, where `com!` reads
    /// a component.
    pub composing: bool,
    pub preview_models: Option<Vec<(LocalId, DefId)>>,
    /// Lowering the values of a `ui!` tree, where `id("name")` and
    /// `id(name)` look the widget up as the native expansion does.
    pub id_lookups: bool,
    /// Keys to reserve, as earlier siblings refer to them, at the start of
    /// the build of the widget lowered next.
    pub reserve_now: Vec<String>,
    /// The key the widget lowered next was reserved under.
    pub reserved_widget: Option<String>,
    /// Set by a widget lowering its children: the reservations of a list
    /// whose first node is not a widget go to the end of its build.
    pub parent_reserves: Option<Vec<Expr>>,
    /// The `animated!` locals of a `#[compose]`, by name, with the type of
    /// the value each presents.
    pub animated: Vec<(String, Ty)>,
    /// Locals that name a component of the current query row.
    pub rows: std::collections::HashMap<LocalId, super::system::RowAlias>,
    /// Names bound to a `res!(mut T)` resource: its namespace and the ID of
    /// its `ResourceGet` callable.
    pub resources: std::collections::HashMap<LocalId, (&'static str, u16)>,
    /// `commands!` parameters of a `#[system]`, by name.
    pub commands: Vec<String>,
    /// Inside an inline `on E { .. }` event closure, where `commands!()`
    /// stages commands on the deferred command buffer.
    pub inline_commands: bool,
    /// Set when an inline event closure staged a `commands!()` call.
    pub used_inline_commands: bool,
    /// Errors reported before this body was lowered (see
    /// [`Self::tainted`]).
    pub errors_before: usize,
    /// The result type is the body's own (`impl Trait` return).
    pub opaque_ret: bool,
    /// The body returns an iterator value, with this declared item type.
    pub iter_ret: Option<Option<Ty>>,
    /// Iterator values used in the body (see `iter_shape`).
    pub shape_uses: super::iter_shape::ShapeUses,
    /// Whether the closure value lowered last was `move`, and the locals
    /// it captures.
    pub last_closure: Option<(bool, Vec<LocalId>)>,
    /// The locals before this index are the function's parameters.
    pub n_params: usize,
    /// Statements binding the iterator values of the chain being expanded.
    pub iv_stmts: Vec<Stmt>,
    /// Current expression-level `macro_rules!` expansion nesting depth.
    pub macro_depth: u32,
    /// Active non-tail expression-macro `block` re-entry depth on the Rust stack.
    pub macro_stack_depth: u32,
}

/// First placeholder id of a generic call (see [`FnCx::generic_calls`]).
const PENDING: u32 = 0xF000_0000;

pub(crate) fn mk(kind: ExprKind, ty: Ty, span: Span) -> Expr {
    Expr { kind, ty, span }
}

/// The text of a string literal, seen through references and its
/// conversions into a `String` (`"..".to_string()`, `String::from("..")`).
pub(crate) fn literal_text(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Lit(Lit::Str(s)) => Some(s),
        ExprKind::Ref(_, inner) | ExprKind::Deref(inner) => literal_text(inner),
        ExprKind::Call {
            callee: Callee::Intrinsic(name),
            args,
        } if args.len() == 1
            && matches!(
                name.as_str(),
                "String::from" | "str::to_string" | "str::to_owned"
            ) =>
        {
            literal_text(&args[0])
        }
        _ => None,
    }
}

/// A `String` argument of a native call made from a string literal, as
/// the literal itself: it crosses as module text, so a callee taking
/// `Cow<'static, str>` borrows it and one taking `String` copies it once.
pub(crate) fn literal_string(e: Expr) -> Expr {
    match literal_text(&e) {
        Some(s) if e.ty == Ty::String => mk(ExprKind::Lit(Lit::Str(s.into())), Ty::String, e.span),
        _ => e,
    }
}

pub(crate) fn unit(span: Span) -> Expr {
    mk(ExprKind::Lit(Lit::Unit), Ty::Unit, span)
}

pub(crate) fn err_expr(span: Span) -> Expr {
    mk(ExprKind::Error, Ty::Error, span)
}

/// Lower the body of a function, returning Section 20 view metadata when
/// `item` is a `#[view]`.
pub(crate) fn lower_fn_body(
    cx: &mut Cx<'_>,
    item: DefId,
    self_ty: Option<Ty>,
    sig: &FnSig,
    row_params: &[Option<super::RowParam>],
) -> (Body, Option<super::view::LoweredViewMeta>) {
    let def = cx.def(item);
    let (sig_syn, block) = match &def.node {
        ItemNode::Fn { sig, body } => (sig.as_ref(), body.as_deref()),
        _ => unreachable!("not a function"),
    };
    let mut f = FnCx::new(cx, def.module, def.file, self_ty, sig.ret.clone());
    f.seed_opaque_return();
    f.in_const = def.attrs.is_const_fn;
    f.scopes.push(Vec::new());
    let mut params = Vec::new();
    let mut prologue = Vec::new();
    let mut view_meta = None;
    if def.attrs.view {
        let parsed = f.cx.krate.views.get(&item).cloned();
        let paint_param = parsed.as_ref().and_then(|v| {
            v.params
                .iter()
                .find(|p| matches!(p.kind, crate::hir::view::ViewParamKind::Paint))
        });
        let entity_param = parsed.as_ref().and_then(|v| {
            v.params
                .iter()
                .find(|p| matches!(p.kind, crate::hir::view::ViewParamKind::Entity))
        });
        let paint_ty = sig.params.first().cloned().unwrap_or(Ty::Error);
        let entity_ty = sig.params.get(1).cloned().unwrap_or(Ty::Error);
        let (paint_name, paint_span) = match paint_param {
            Some(p) => (p.name.unraw().to_string(), Span::of(def.file, p.span)),
            None => ("<paint>".to_string(), def.span),
        };
        let paint_local = f.new_local(&paint_name, paint_ty, false, paint_span);
        if paint_param.is_some() {
            f.bind_name(&paint_name, paint_local);
        }
        params.push(paint_local);

        let (entity_name, entity_span) = match entity_param {
            Some(p) => (p.name.unraw().to_string(), Span::of(def.file, p.span)),
            None => ("<entity>".to_string(), def.span),
        };
        let entity_local = f.new_local(&entity_name, entity_ty, false, entity_span);
        if entity_param.is_some() {
            f.bind_name(&entity_name, entity_local);
        }
        params.push(entity_local);

        if let Some(parsed) = parsed {
            let (view_prologue, meta) = f.bind_view_params(&parsed, entity_local);
            prologue = view_prologue;
            view_meta = meta;
        }
    } else {
        if def.attrs.system {
            prologue = f.bind_system_params(&sig_syn.inputs);
        }
        let inputs = sig_syn
            .inputs
            .iter()
            .filter(|input| !(def.attrs.system && crate::hir::system::is_scheduled(input)));
        for (param_idx, (input, ty)) in inputs.zip(sig.params.iter()).enumerate() {
            if let Some(rp) = row_params.get(param_idx).copied().flatten() {
                let span = match input {
                    syn::FnArg::Receiver(r) => Span::of_node(def.file, r),
                    syn::FnArg::Typed(pt) => Span::of_node(def.file, &pt.pat),
                };
                let entity_local = f.new_local("<row_entity>", ty.clone(), false, span);
                params.push(entity_local);
                let row_ty = Ty::Ref(rp.mutable, Box::new(f.component_ty(rp.comp)));
                match input {
                    syn::FnArg::Receiver(_) => {
                        let id = f.new_local("self", row_ty, false, span);
                        f.rows.insert(
                            id,
                            super::system::RowAlias::new(entity_local, rp.comp, rp.mutable),
                        );
                        f.bind_name("self", id);
                    }
                    syn::FnArg::Typed(pt) => {
                        if let syn::Pat::Ident(pi) = pt.pat.as_ref()
                            && pi.subpat.is_none()
                            && pi.by_ref.is_none()
                        {
                            let name = pi.ident.unraw().to_string();
                            let id = f.new_local(&name, row_ty, pi.mutability.is_some(), span);
                            f.rows.insert(
                                id,
                                super::system::RowAlias::new(entity_local, rp.comp, rp.mutable),
                            );
                            f.bind_name(&name, id);
                        } else {
                            let init = mk(
                                ExprKind::ComponentRow {
                                    entity: entity_local,
                                    comp: rp.comp,
                                },
                                row_ty.clone(),
                                span,
                            );
                            let pat = f.pat(&pt.pat, &row_ty);
                            f.check_irrefutable(&pat);
                            prologue.push(Stmt::Let {
                                pat,
                                init: Some(init),
                                otherwise: None,
                            });
                        }
                    }
                }
                continue;
            }
            match input {
                syn::FnArg::Receiver(r) => {
                    let id = f.new_local(
                        "self",
                        ty.clone(),
                        r.mutability.is_some() && r.reference.is_none(),
                        Span::of_node(def.file, r),
                    );
                    f.bind_name("self", id);
                    params.push(id);
                }
                syn::FnArg::Typed(pt) => {
                    let span = Span::of_node(def.file, &pt.pat);
                    if let syn::Pat::Ident(pi) = pt.pat.as_ref()
                        && pi.subpat.is_none()
                        && pi.by_ref.is_none()
                    {
                        let name = pi.ident.unraw().to_string();
                        let id = f.new_local(&name, ty.clone(), pi.mutability.is_some(), span);
                        f.bind_name(&name, id);
                        params.push(id);
                    } else {
                        let id = f.new_local("<param>", ty.clone(), false, span);
                        params.push(id);
                        let init = mk(ExprKind::Local(id), ty.clone(), span);
                        let pat = f.pat(&pt.pat, ty);
                        f.check_irrefutable(&pat);
                        prologue.push(Stmt::Let {
                            pat,
                            init: Some(init),
                            otherwise: None,
                        });
                    }
                }
            }
        }
    }
    f.n_params = f.locals.len();
    // A returned iterator: the tail chain becomes the iterator value.
    let shaped_block;
    let block = match block {
        Some(b) if f.iter_ret.is_some() => {
            let mut b = b.clone();
            match b.stmts.last_mut() {
                Some(syn::Stmt::Expr(e, None)) => {
                    let inner = e.clone();
                    *e = syn::parse_quote_spanned!(syn::spanned::Spanned::span(&inner)=> __mir_iter_shape!(#inner));
                }
                _ => f.push_diag(
                    Diagnostic::error(
                        codes::IMPL_TRAIT,
                        def.span,
                        "a function returning `impl Iterator` must end in the iterator it returns",
                    )
                    .help(
                        "make the iterator chain the last expression of the body, without `return`",
                    ),
                ),
            }
            shaped_block = b;
            Some(&shaped_block)
        }
        other => other,
    };
    let value = match block {
        Some(b) if def.attrs.compose => {
            let ret = f.ret_ty.clone();
            let props = match &def.node {
                ItemNode::Fn { sig, .. } => super::ui::prop_params(sig),
                _ => Default::default(),
            };
            f.preview_models = def.attrs.preview.then(Vec::new);
            f.compose_body(b, &ret, &props)
        }
        Some(b) if !def.attrs.intrinsic => {
            let ret = f.ret_ty.clone();
            let body = f.block(b, Some(&ret));
            let body = f.coerce(body, &ret);
            if prologue.is_empty() {
                body
            } else {
                let span = body.span;
                let ty = body.ty.clone();
                mk(
                    ExprKind::Block(Block {
                        stmts: prologue,
                        tail: Some(Box::new(body)),
                    }),
                    ty,
                    span,
                )
            }
        }
        // Intrinsics and bodiless trait methods: the code generator supplies the body.
        _ => mk(ExprKind::Error, Ty::Never, def.span),
    };
    f.record_opaque_return(def.span);
    (f.finish(params, value), view_meta)
}

/// Lower a constant expression; `None` when it had errors.
pub(crate) fn lower_const_body(
    cx: &mut Cx<'_>,
    module: DefId,
    self_ty: Option<Ty>,
    file: FileId,
    expr: &syn::Expr,
    expected: Option<Ty>,
) -> Option<Body> {
    lower_const_body_with(cx, module, self_ty, file, expr, expected, true)
}

pub(crate) fn lower_const_body_with(
    cx: &mut Cx<'_>,
    module: DefId,
    self_ty: Option<Ty>,
    file: FileId,
    expr: &syn::Expr,
    expected: Option<Ty>,
    in_const: bool,
) -> Option<Body> {
    let before = cx.diags.error_count();
    let ret = expected.clone().unwrap_or(Ty::Error);
    let mut f = FnCx::new(cx, module, file, self_ty, ret);
    f.in_const = in_const;
    f.scopes.push(Vec::new());
    let mut value = f.expr(expr, expected.as_ref());
    if let Some(t) = &expected {
        value = f.coerce(value, t);
    }
    let body = f.finish(Vec::new(), value);
    (cx.diags.error_count() == before).then_some(body)
}

impl<'c, 'a> FnCx<'c, 'a> {
    pub fn new(
        cx: &'c mut Cx<'a>,
        module: DefId,
        file: FileId,
        self_ty: Option<Ty>,
        ret_ty: Ty,
    ) -> Self {
        let errors_before = cx.diags.error_count();
        Self {
            cx,
            module,
            file,
            self_ty,
            vars: Vars::default(),
            locals: Vec::new(),
            scopes: Vec::new(),
            ret_ty,
            labels: Vec::new(),
            next_label: 0,
            tmp: 0,
            in_const: false,
            style_builders: false,
            in_style_binding: false,
            pending_arg: None,
            update_receiver: None,
            niche_frames: Vec::new(),
            in_niche_template: false,
            inlined_composes: Vec::new(),
            compose_props: std::collections::BTreeSet::new(),
            or_binds: Vec::new(),
            deferred: Vec::new(),
            exit_cleanups: Vec::new(),
            iter_post: proc_macro2::TokenStream::new(),
            generic_calls: Vec::new(),
            erased_fills: Vec::new(),
            pending_intos: Vec::new(),
            int_lits: Vec::new(),
            closures: Vec::new(),
            queries: Vec::new(),
            composing: false,
            preview_models: None,
            id_lookups: false,
            reserve_now: Vec::new(),
            reserved_widget: None,
            parent_reserves: None,
            animated: Vec::new(),
            rows: std::collections::HashMap::new(),
            resources: std::collections::HashMap::new(),
            commands: Vec::new(),
            inline_commands: false,
            used_inline_commands: false,
            errors_before,
            opaque_ret: false,
            iter_ret: None,
            shape_uses: Default::default(),
            last_closure: None,
            n_params: 0,
            iv_stmts: Vec::new(),
            macro_depth: 0,
            macro_stack_depth: 0,
        }
    }

    // ------------------------------------------------------------ helpers

    pub fn span(&self, node: &impl Spanned) -> Span {
        Span::of_node(self.file, node)
    }

    /// Report an error; an empty message means the cause was already
    /// reported.
    pub fn error(&mut self, code: Code, span: Span, message: impl Into<String>) {
        let message = message.into();
        if !message.is_empty() {
            self.cx.error(code, span, message);
        }
    }

    pub fn push_diag(&mut self, diag: Diagnostic) {
        self.cx.diags.push(diag);
    }

    pub fn new_local(&mut self, name: &str, ty: Ty, mutable: bool, span: Span) -> LocalId {
        self.locals.push(LocalDecl {
            name: name.to_string(),
            ty,
            mutable,
            span,
        });
        LocalId(self.locals.len() as u32 - 1)
    }

    pub fn bind_name(&mut self, name: &str, id: LocalId) {
        self.scopes
            .last_mut()
            .expect("scope")
            .push((name.to_string(), id));
    }

    pub fn lookup_local(&self, name: &str) -> Option<LocalId> {
        self.scopes
            .iter()
            .rev()
            .flat_map(|s| s.iter().rev())
            .find(|(n, _)| n == name)
            .map(|(_, id)| *id)
    }

    /// If `place` denotes a live registered `#[model]` instance (reached by
    /// dereferencing a model handle or via an owned child field), return its
    /// ADT [`DefId`]. Plain local values of a model struct return `None`.
    fn live_model_assign_target(&mut self, place: &Expr) -> Option<DefId> {
        let Ty::Adt(adt_id) = self.shallow(&place.ty) else {
            return None;
        };
        if !self.cx.adt(adt_id).is_some_and(|a| a.is_model) {
            return None;
        }
        match &place.kind {
            ExprKind::Deref(_) => Some(adt_id),
            ExprKind::Field(base, _) if self.is_live_model_expr(base) => Some(adt_id),
            _ => None,
        }
    }

    fn is_live_model_expr(&mut self, expr: &Expr) -> bool {
        let ty = self.shallow(&expr.ty);
        if let Ty::Ref(_, inner) = &ty {
            let mut cur = self.shallow(inner);
            while let Ty::Ref(_, next) = cur {
                cur = self.shallow(&next);
            }
            if let Ty::Adt(id) = cur
                && self.cx.adt(id).is_some_and(|a| a.is_model)
            {
                return true;
            }
        }
        match &expr.kind {
            ExprKind::Deref(x) | ExprKind::Ref(_, x) => self.is_live_model_expr(x),
            ExprKind::Field(base, _) => {
                self.is_live_model_expr(base)
                    && matches!(
                        self.shallow(&expr.ty),
                        Ty::Adt(id) if self.cx.adt(id).is_some_and(|a| a.is_model)
                    )
            }
            _ => false,
        }
    }

    /// The value of a substituted `const` body, its locals appended to
    /// this body's.
    fn inline_body(&mut self, id: DefId, body: crate::thir::Body) -> Expr {
        let mut value = body.value;
        if !body.locals.is_empty() {
            let base = self.locals.len() as u32;
            self.locals.extend(body.locals);
            super::mono::shift_locals(&mut value, base);
        }
        if self.in_style_binding
            && matches!(&value.ty, Ty::Extern(t) if t.namespace == "mirui" && t.desc.name == "StylePreset")
        {
            let ty = value.ty.clone();
            let span = value.span;
            return mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic(format!("style::constant::{}", id.0)),
                    args: vec![value],
                },
                ty,
                span,
            );
        }
        value
    }

    pub fn fresh_ident(&mut self, hint: &str) -> Ident {
        self.tmp += 1;
        format_ident!("__mir_{}{}", hint, self.tmp)
    }

    pub fn new_label(&mut self) -> LabelId {
        self.next_label += 1;
        LabelId(self.next_label - 1)
    }

    /// Bind `value` to a fresh local named `name`, visible to later syntax.
    pub fn temp_stmt(&mut self, name: &Ident, value: Expr, mutable: bool) -> (Stmt, LocalId) {
        let span = value.span;
        let ty = value.ty.clone();
        let id = self.new_local(&name.to_string(), ty.clone(), mutable, span);
        self.bind_name(&name.to_string(), id);
        (
            Stmt::Let {
                pat: Pat {
                    kind: PatKind::Binding {
                        local: id,
                        by_ref: None,
                        sub: None,
                    },
                    ty,
                    span,
                },
                init: Some(value),
                otherwise: None,
            },
            id,
        )
    }

    pub fn shallow(&self, ty: &Ty) -> Ty {
        self.vars.shallow(ty)
    }

    /// Fully resolved type for messages.
    pub fn show(&self, ty: &Ty) -> String {
        let s = self.vars.shallow(ty);
        if self.vars.is_int_var(&s) {
            return "{integer}".into();
        }
        if self.vars.is_float_var(&s) {
            return "{float}".into();
        }
        if let Some(c) = self.show_closure(&s) {
            return c;
        }
        let mut unresolved = false;
        let r = self.vars.resolve(&s, &mut unresolved);
        if unresolved {
            return "_".into();
        }
        self.cx.ty_name(&r)
    }

    pub fn mismatch(&mut self, span: Span, expected: &Ty, found: &Ty) {
        let e = self.vars.shallow(expected);
        let f = self.vars.shallow(found);
        if e.contains_error() || f.contains_error() {
            return;
        }
        let msg = format!(
            "mismatched types: expected `{}`, found `{}`",
            self.show(&e),
            self.show(&f)
        );
        self.error(codes::TYPE_MISMATCH, span, msg);
    }

    /// Coerce `e` to `target` (reborrow, unsize, `&String` → `&str`, auto-deref,
    /// `!` → anything) or unify.
    pub fn coerce(&mut self, e: Expr, target: &Ty) -> Expr {
        let src = self.shallow(&e.ty);
        let tgt = self.shallow(target);
        if matches!(src, Ty::Never) {
            return e;
        }
        if let (Ty::Ref(m1, a), Ty::Ref(m2, b)) = (&src, &tgt) {
            let a = self.shallow(a);
            let b = self.shallow(b);
            if *m1 || !*m2 {
                let snapshot = self.vars.clone();
                if self.vars.unify(&a, &b) {
                    let mut e = e;
                    if m1 != m2 {
                        e.ty = Ty::Ref(*m2, Box::new(b));
                    }
                    return e;
                }
                self.vars = snapshot;
                match (&a, &b) {
                    (Ty::Array(t, _), Ty::Slice(u)) | (Ty::Vec(t), Ty::Slice(u)) => {
                        if self.vars.unify(t, u) {
                            let span = e.span;
                            return mk(
                                ExprKind::Unsize(Box::new(e)),
                                Ty::Ref(*m2, Box::new(Ty::Slice(u.clone()))),
                                span,
                            );
                        }
                    }
                    (Ty::Cow(t), Ty::Slice(u)) if !*m2 => {
                        if self.vars.unify(t, u) {
                            let span = e.span;
                            return self.cow_as_slice(e, (**u).clone(), span);
                        }
                    }
                    (Ty::String, Ty::Str) => {
                        let span = e.span;
                        return mk(
                            ExprKind::Call {
                                callee: Callee::Intrinsic("String::as_str".into()),
                                args: vec![e],
                            },
                            Ty::Ref(false, Box::new(Ty::Str)),
                            span,
                        );
                    }
                    (Ty::Ref(_, inner), _) => {
                        let span = e.span;
                        let inner = (**inner).clone();
                        let m_inner = matches!(a, Ty::Ref(true, _));
                        let derefed = mk(
                            ExprKind::Deref(Box::new(e)),
                            Ty::Ref(m_inner, Box::new(inner)),
                            span,
                        );
                        return self.coerce(derefed, target);
                    }
                    _ => {}
                }
            }
        }
        if !self.vars.unify(&e.ty, target) {
            self.mismatch(e.span, target, &e.ty);
        }
        e
    }

    /// Join two branch types (`if` / `match`): unify unless one diverges.
    pub fn join(&mut self, a: &Ty, b: &Ty, span: Span) -> Ty {
        let sa = self.shallow(a);
        let sb = self.shallow(b);
        if matches!(sa, Ty::Never) {
            return sb;
        }
        if matches!(sb, Ty::Never) {
            return sa;
        }
        if !self.vars.unify(&sa, &sb) {
            self.mismatch(span, &sa, &sb);
            return Ty::Error;
        }
        sa
    }

    // ------------------------------------------------------------ finishing

    pub fn finish(mut self, params: Vec<LocalId>, mut value: Expr) -> Body {
        self.report_unclaimed_iterators();
        self.settle_into_literals();
        let mut reported = std::collections::BTreeSet::new();
        self.zonk_expr(&mut value, &mut reported);
        self.check_matches(&value);
        self.finish_closures(&mut reported);
        let locals = std::mem::take(&mut self.locals);
        let mut out = Vec::new();
        for mut l in locals {
            let mut unresolved = false;
            l.ty = self.vars.resolve(&l.ty, &mut unresolved);
            if unresolved && !self.tainted() && reported.insert(l.span) {
                self.cx.diags.push(Diagnostic::error(
                    codes::TYPE_ANNOTATIONS_NEEDED,
                    l.span,
                    format!("type annotations needed for `{}`", l.name),
                ));
            }
            out.push(l);
        }
        for (span, ty, callee) in std::mem::take(&mut self.erased_fills) {
            let mut unresolved = false;
            let ty = self.vars.resolve(&ty, &mut unresolved);
            if unresolved || self.tainted() || self.cx.is_plain(&ty, 0) {
                continue;
            }
            self.cx.diags.push(Diagnostic::error(
                codes::ERASED_NOT_PLAIN,
                span,
                format!(
                    "`{callee}` keeps its argument as plain slots, and `{}` holds a string, a vector, a reference, a closure, a model handle or a native object",
                    self.cx.ty_name(&ty)
                ),
            ));
        }
        // In a body with errors, a literal's type may be a default the
        // error left in place.
        let lits = std::mem::take(&mut self.int_lits);
        let lits = if self.tainted() { Vec::new() } else { lits };
        for (span, value, ty) in lits {
            let mut unresolved = false;
            if let Ty::Int(i) = self.vars.resolve(&ty, &mut unresolved) {
                let (lo, hi) = i.range();
                if value < lo || value > hi {
                    self.error(
                        codes::LITERAL_OUT_OF_RANGE,
                        span,
                        format!(
                            "literal `{value}` is out of range for `{}` ({lo}..={hi})",
                            i.name()
                        ),
                    );
                }
            }
        }
        Body {
            params,
            locals: out,
            value,
        }
    }

    /// A numeric literal passed to a `T: Into<Target>` parameter of a
    /// generic call: the one `From` source of its kind on `Target`, else
    /// `i32` / `f64`, as rustc infers (`fixed(5.5)` is `f32` when `Fixed`
    /// converts only from `f32`).
    fn settle_into_literals(&mut self) {
        for k in 0..self.generic_calls.len() {
            let (item, _, args, _) = self.generic_calls[k].clone();
            for (param, target) in self.cx.written_into_bounds(item) {
                let arg = super::mono::subst(&param, &args);
                let target = super::mono::subst(&target, &args);
                let target = self.shallow(&target);
                if let Some(t) = self.literal_type_for_into(&arg, Some(&target)) {
                    self.vars.unify(&arg, &t);
                }
            }
        }
    }

    /// `x.into()` (`x` of type `from`) whose target `to` was left to the
    /// rest of the body, as rustc infers it: `x` itself when nothing else
    /// fixed the target, else the conversion into it.
    fn settle_into(&mut self, x: Expr, from: Ty, to: Ty, span: Span) -> Expr {
        let to = self.shallow(&to);
        let from = self.shallow(&from);
        if matches!(to, Ty::Infer(_)) {
            self.vars.unify(&to, &from);
            return x;
        }
        if to == from || to.is_error() || from.is_error() {
            return x;
        }
        if matches!(from, Ty::Int(_) | Ty::Float(_)) && matches!(to, Ty::Int(_) | Ty::Float(_)) {
            return self.numeric_into(x, &to, span);
        }
        if let Some(e) = self.convert_via_from(&x, &from, Some(&to), span) {
            return e;
        }
        if !self.tainted() {
            let d = Diagnostic::error(
                codes::TRAIT_BOUND,
                span,
                format!(
                    "the trait bound `{}: From<{}>` is not satisfied",
                    self.show(&to),
                    self.show(&from)
                ),
            );
            self.push_diag(d);
        }
        err_expr(span)
    }

    /// A placeholder for a generic call (see [`Self::generic_calls`]).
    pub fn pending_instance(&mut self, item: DefId, self_ty: Option<Ty>, args: Vec<Ty>) -> FnId {
        self.pending_instance_with_rows(item, self_ty, args, Vec::new())
    }

    pub(crate) fn pending_instance_with_rows(
        &mut self,
        item: DefId,
        self_ty: Option<Ty>,
        args: Vec<Ty>,
        row_params: Vec<Option<super::RowParam>>,
    ) -> FnId {
        self.generic_calls.push((item, self_ty, args, row_params));
        FnId(PENDING + self.generic_calls.len() as u32 - 1)
    }

    /// The instance a placeholder stands for, now that its type arguments
    /// are known.
    fn instantiate(
        &mut self,
        id: FnId,
        span: Span,
        reported: &mut std::collections::BTreeSet<Span>,
    ) -> FnId {
        if id.0 < PENDING {
            return id;
        }
        let (item, self_ty, args, row_params) =
            self.generic_calls[(id.0 - PENDING) as usize].clone();
        let mut unresolved = false;
        let self_ty = self_ty.map(|t| self.vars.resolve(&t, &mut unresolved));
        let args: Vec<Ty> = args
            .iter()
            .map(|t| self.vars.resolve(t, &mut unresolved))
            .collect();
        if unresolved || args.iter().any(Ty::contains_error) {
            if unresolved && !self.tainted() && reported.insert(span) {
                self.cx.diags.push(Diagnostic::error(
                    codes::TYPE_ANNOTATIONS_NEEDED,
                    span,
                    format!(
                        "type annotations needed for the generic parameters of `{}`",
                        self.cx.def(item).name
                    ),
                ));
            }
            return FnId(0);
        }
        let (item, self_ty, args) = self.cx.resolve_trait_call(item, self_ty, args);
        if !self.cx.check_bounds(item, self_ty.as_ref(), &args, span) {
            return FnId(0);
        }
        self.cx.instance_with_rows(item, self_ty, args, row_params)
    }

    fn zonk_ty(
        &mut self,
        ty: &mut Ty,
        span: Span,
        reported: &mut std::collections::BTreeSet<Span>,
    ) {
        let mut unresolved = false;
        let r = self.vars.resolve(ty, &mut unresolved);
        if unresolved && !self.tainted() && reported.insert(span) {
            self.cx.diags.push(Diagnostic::error(
                codes::TYPE_ANNOTATIONS_NEEDED,
                span,
                "type annotations needed",
            ));
        }
        self.cx.note_adts(&r);
        *ty = r;
    }

    fn zonk_pat(&mut self, p: &mut Pat, reported: &mut std::collections::BTreeSet<Span>) {
        self.zonk_ty(&mut p.ty, p.span, reported);
        match &mut p.kind {
            PatKind::Binding { sub: Some(s), .. } => self.zonk_pat(s, reported),
            PatKind::Tuple(ps) | PatKind::Or(ps) => {
                for q in ps {
                    self.zonk_pat(q, reported);
                }
            }
            PatKind::Adt { fields, .. } => {
                for (_, q) in fields {
                    self.zonk_pat(q, reported);
                }
            }
            PatKind::LangVariant { value: Some(v), .. } | PatKind::Deref(v) => {
                self.zonk_pat(v, reported)
            }
            PatKind::Slice {
                prefix,
                rest,
                suffix,
            } => {
                for q in prefix.iter_mut().chain(suffix.iter_mut()) {
                    self.zonk_pat(q, reported);
                }
                if let Some(r) = rest {
                    self.zonk_pat(r, reported);
                }
            }
            _ => {}
        }
    }

    pub(super) fn zonk_expr(
        &mut self,
        e: &mut Expr,
        reported: &mut std::collections::BTreeSet<Span>,
    ) {
        if let ExprKind::Call {
            callee: Callee::Intrinsic(name),
            args,
        } = &mut e.kind
            && let Some(k) = name.strip_prefix("__into#")
            && let Ok(k) = k.parse::<usize>()
            && let [arg] = &mut args[..]
        {
            let arg = std::mem::replace(arg, err_expr(e.span));
            *e = self.settle_into(arg, self.pending_intos[k].clone(), e.ty.clone(), e.span);
        }
        self.zonk_ty(&mut e.ty, e.span, reported);
        let span = e.span;
        match &mut e.kind {
            ExprKind::Unary(_, a)
            | ExprKind::Cast(a)
            | ExprKind::Field(a, _)
            | ExprKind::Deref(a)
            | ExprKind::Ref(_, a)
            | ExprKind::Unsize(a)
            | ExprKind::Repeat(a, _)
            | ExprKind::VariantIndex(a)
            | ExprKind::Len(a)
            | ExprKind::Query { body: a, .. }
            | ExprKind::Loop { body: a, .. } => self.zonk_expr(a, reported),
            ExprKind::Binary(_, a, b)
            | ExprKind::Logic(_, a, b)
            | ExprKind::Assign(a, b)
            | ExprKind::AssignOp(_, a, b)
            | ExprKind::Index(a, b)
            | ExprKind::VecRepeat(a, b) => {
                self.zonk_expr(a, reported);
                self.zonk_expr(b, reported);
            }
            ExprKind::Call { callee, args } => {
                if let Callee::Indirect(f) = callee {
                    self.zonk_expr(f, reported);
                }
                if let Callee::Fn(id) = callee {
                    *id = self.instantiate(*id, span, reported);
                }
                for a in args {
                    self.zonk_expr(a, reported);
                }
            }
            ExprKind::SubSlice {
                base, start, end, ..
            } => {
                self.zonk_expr(base, reported);
                if let Some(s) = start {
                    self.zonk_expr(s, reported);
                }
                if let Some(x) = end {
                    self.zonk_expr(x, reported);
                }
            }
            ExprKind::Adt { ty, fields, .. } => {
                self.zonk_ty(ty, span, reported);
                for f in fields {
                    self.zonk_expr(f, reported);
                }
            }
            ExprKind::LangVariant { value, .. }
            | ExprKind::Return(value)
            | ExprKind::Break { value, .. } => {
                if let Some(v) = value {
                    self.zonk_expr(v, reported);
                }
            }
            ExprKind::Tuple(xs)
            | ExprKind::Command { args: xs, .. }
            | ExprKind::Array(xs)
            | ExprKind::VecLit(xs) => {
                for x in xs {
                    self.zonk_expr(x, reported);
                }
            }
            ExprKind::Block(b) => self.zonk_block(b, reported),
            ExprKind::If {
                cond,
                then,
                otherwise,
            } => {
                self.zonk_expr(cond, reported);
                self.zonk_expr(then, reported);
                if let Some(o) = otherwise {
                    self.zonk_expr(o, reported);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.zonk_expr(scrutinee, reported);
                for arm in arms {
                    self.zonk_pat(&mut arm.pat, reported);
                    if let Some(g) = &mut arm.guard {
                        self.zonk_expr(g, reported);
                    }
                    self.zonk_expr(&mut arm.body, reported);
                }
            }
            ExprKind::FnPtr(id) => *id = self.instantiate(*id, span, reported),
            ExprKind::Ui(tree) => {
                for e in tree.exprs_mut() {
                    self.zonk_expr(e, reported);
                }
            }
            ExprKind::Lit(_)
            | ExprKind::Local(_)
            | ExprKind::Const(_)
            | ExprKind::Static(_)
            | ExprKind::Continue(_)
            | ExprKind::Trap(_, None)
            | ExprKind::ComponentRow { .. }
            | ExprKind::HasComponent { .. }
            | ExprKind::ResourceRow { .. }
            | ExprKind::ModuleEvent(_)
            | ExprKind::ModelHandle(_)
            | ExprKind::Error => {}
            ExprKind::Trap(_, Some(m)) => self.zonk_expr(m, reported),
        }
    }

    fn zonk_block(&mut self, b: &mut Block, reported: &mut std::collections::BTreeSet<Span>) {
        for s in &mut b.stmts {
            match s {
                Stmt::Let {
                    pat,
                    init,
                    otherwise,
                    ..
                } => {
                    self.zonk_pat(pat, reported);
                    if let Some(i) = init {
                        self.zonk_expr(i, reported);
                    }
                    if let Some(o) = otherwise {
                        self.zonk_expr(o, reported);
                    }
                }
                Stmt::Expr(e) => self.zonk_expr(e, reported),
            }
        }
        if let Some(t) = &mut b.tail {
            self.zonk_expr(t, reported);
        }
    }

    // ------------------------------------------------------------ blocks

    pub fn block(&mut self, b: &syn::Block, expected: Option<&Ty>) -> Expr {
        let span = self.span(b);
        let outer = self.module;
        self.module = self.cx.krate.block_module(span).unwrap_or(outer);
        self.scopes.push(Vec::new());
        let e = self.stmts(&b.stmts, expected, span);
        self.scopes.pop();
        self.module = outer;
        e
    }

    pub fn stmts(&mut self, stmts: &[syn::Stmt], expected: Option<&Ty>, span: Span) -> Expr {
        let inlined = self.inline_iterator_lets(stmts);
        let stmts = inlined.as_deref().unwrap_or(stmts);
        let mut out = Vec::new();
        let mut tail = None;
        let mut diverges = false;
        for (i, stmt) in stmts.iter().enumerate() {
            let is_last = i + 1 == stmts.len();
            match stmt {
                syn::Stmt::Local(local) => {
                    if let Some(init) = &local.init
                        && let Some(stmts) = self.let_else_query_get(init, &local.pat)
                    {
                        out.extend(stmts);
                        continue;
                    }
                    let s = self.let_stmt(local);
                    out.push(s);
                }
                syn::Stmt::Item(item) => {
                    let span = self.span(item);
                    if self.cx.krate.is_block_item(span) {
                        continue;
                    }
                    self.push_diag(
                        Diagnostic::error(
                            codes::UNSUPPORTED_ITEM,
                            span,
                            "items inside function bodies are not supported in dynamic modules",
                        )
                        .help("move the item to module level, next to this function"),
                    );
                    // Uses of the item's name resolve to the error, silently.
                    let name = match item {
                        syn::Item::Fn(f) => Some(&f.sig.ident),
                        syn::Item::Const(c) => Some(&c.ident),
                        syn::Item::Static(st) => Some(&st.ident),
                        _ => None,
                    };
                    if let Some(name) = name {
                        let id = self.new_local(&name.to_string(), Ty::Error, false, span);
                        self.bind_name(&name.to_string(), id);
                    }
                    out.push(Stmt::Expr(err_expr(span)));
                }
                syn::Stmt::Expr(e, semi) => {
                    if is_last && semi.is_none() {
                        let v = self.expr(e, expected);
                        tail = Some(Box::new(v));
                    } else {
                        let v = if semi.is_none() && is_block_like(e) {
                            let v = self.expr(e, Some(&Ty::Unit));
                            self.coerce(v, &Ty::Unit)
                        } else {
                            self.expr(e, None)
                        };
                        if matches!(self.shallow(&v.ty), Ty::Never) {
                            diverges = true;
                        }
                        out.push(Stmt::Expr(v));
                    }
                }
                syn::Stmt::Macro(m) => {
                    let as_expr = syn::Expr::Macro(syn::ExprMacro {
                        attrs: m.attrs.clone(),
                        mac: m.mac.clone(),
                    });
                    if is_last && m.semi_token.is_none() {
                        let v = self.expr(&as_expr, expected);
                        tail = Some(Box::new(v));
                    } else {
                        let v = self.expr(&as_expr, None);
                        if matches!(self.shallow(&v.ty), Ty::Never) {
                            diverges = true;
                        }
                        out.push(Stmt::Expr(v));
                    }
                }
            }
        }
        let ty = match &tail {
            Some(t) => t.ty.clone(),
            None if diverges => Ty::Never,
            None => Ty::Unit,
        };
        mk(ExprKind::Block(Block { stmts: out, tail }), ty, span)
    }

    pub(super) fn let_stmt(&mut self, local: &syn::Local) -> Stmt {
        let span = self.span(local);
        let (pat_syn, ty) = match &local.pat {
            syn::Pat::Type(pt) => {
                let t = self.lower_ty(&pt.ty);
                (pt.pat.as_ref(), t)
            }
            other => (other, self.vars.general()),
        };
        if let Some(init) = &local.init
            && init.diverge.is_none()
            && let Some(s) = self.iterator_let(local, pat_syn, &ty, span)
        {
            return s;
        }
        let (init, otherwise) = match &local.init {
            Some(init) => {
                let v = self.expr(&init.expr, Some(&ty));
                let v = self.coerce(v, &ty);
                let otherwise = init.diverge.as_ref().map(|(_, e)| {
                        let d = self.expr(e, None);
                        if !matches!(self.shallow(&d.ty), Ty::Never | Ty::Error) {
                            self.error(
                                codes::TYPE_MISMATCH,
                                d.span,
                                "the `else` block of `let .. else` must diverge (`return`, `break`, `continue` or panic)",
                            );
                        }
                        Box::new(d)
                    });
                (Some(v), otherwise)
            }
            None => (None, None),
        };
        let mut init = init;
        if otherwise.is_none()
            && let Some(stmt) = self.let_lent_row(pat_syn, &mut init)
        {
            return stmt;
        }
        self.let_rest(pat_syn, &ty, init, otherwise)
    }

    /// `let name = ctx.style();` or `let name = row;`: the name stands for the
    /// component row, as a query row's name does; for a lent call the statement
    /// binds the entity the row is read on.
    fn let_lent_row(&mut self, pat: &syn::Pat, init: &mut Option<Expr>) -> Option<Stmt> {
        let syn::Pat::Ident(pi) = pat else {
            return None;
        };
        if pi.by_ref.is_some() || pi.subpat.is_some() {
            return None;
        }
        if matches!(
            init,
            Some(Expr {
                kind: ExprKind::ComponentRow { .. },
                ..
            })
        ) {
            let row = init.take()?;
            let ExprKind::ComponentRow { entity, comp } = row.kind else {
                unreachable!("checked above")
            };
            let mutable = matches!(self.shallow(&row.ty), Ty::Ref(true, _));
            let name = pi.ident.unraw().to_string();
            let id = self.new_local(&name, row.ty, false, row.span);
            self.rows
                .insert(id, super::system::RowAlias::new(entity, comp, mutable));
            self.bind_name(&name, id);
            return Some(Stmt::Expr(mk(ExprKind::Lit(Lit::Unit), Ty::Unit, row.span)));
        }
        let lent = matches!(init, Some(Expr { kind: ExprKind::Block(Block { stmts, tail: Some(t) }), .. })
            if stmts.len() == 1
                && matches!(t.kind, ExprKind::ComponentRow { comp: CompRef::Native(_), .. }));
        if !lent {
            return None;
        }
        let ExprKind::Block(Block {
            mut stmts,
            tail: Some(row),
        }) = init.take()?.kind
        else {
            unreachable!("checked above")
        };
        let ExprKind::ComponentRow { entity, comp } = row.kind else {
            unreachable!("checked above")
        };
        let name = pi.ident.unraw().to_string();
        let id = self.new_local(&name, row.ty, false, row.span);
        self.rows
            .insert(id, super::system::RowAlias::lent(entity, comp));
        self.bind_name(&name, id);
        stmts.pop()
    }

    pub(super) fn let_rest(
        &mut self,
        pat_syn: &syn::Pat,
        ty: &Ty,
        init: Option<Expr>,
        otherwise: Option<Box<Expr>>,
    ) -> Stmt {
        let first = self.locals.len();
        let pat = self.pat(pat_syn, ty);
        if init.is_none() {
            let depth = self.loop_depth();
            for i in first..self.locals.len() {
                if !self.locals[i].mutable {
                    self.deferred.push((LocalId(i as u32), depth));
                }
            }
        }
        if otherwise.is_none() {
            self.check_irrefutable(&pat);
        }
        Stmt::Let {
            pat,
            init,
            otherwise,
        }
    }

    pub fn lower_ty(&mut self, ty: &syn::Type) -> Ty {
        let self_ty = self.self_ty.clone();
        self.cx.lower_ty(
            self.module,
            self_ty.as_ref(),
            ty,
            self.file,
            Some(&mut self.vars),
        )
    }

    // ------------------------------------------------------------ expressions

    pub fn expr_coerce(&mut self, e: &syn::Expr, target: &Ty) -> Expr {
        let v = self.expr(e, Some(target));
        self.coerce(v, target)
    }

    pub fn expr(&mut self, e: &syn::Expr, expected: Option<&Ty>) -> Expr {
        let span = self.span(e);
        match e {
            syn::Expr::Paren(p) => self.expr(&p.expr, expected),
            syn::Expr::Group(g) => self.expr(&g.expr, expected),
            syn::Expr::Lit(l) => self.lit(&l.lit, expected, span),
            syn::Expr::Path(p) => self.path_expr(p, expected),
            syn::Expr::Block(b) => {
                if let Some(label) = &b.label {
                    return self.labeled_block(label, &b.block, expected, span);
                }
                if b.block.stmts.is_empty() {
                    return mk(
                        ExprKind::Block(Block {
                            stmts: Vec::new(),
                            tail: None,
                        }),
                        Ty::Unit,
                        span,
                    );
                }
                self.block(&b.block, expected)
            }
            syn::Expr::Unsafe(u) => {
                self.error(
                    codes::UNSAFE,
                    span,
                    "`unsafe` blocks are not supported in dynamic modules",
                );
                let _ = u;
                err_expr(span)
            }
            syn::Expr::Binary(b) => self.binary(b, expected),
            syn::Expr::Unary(u) => self.unary(u, expected),
            syn::Expr::Assign(a) => {
                let place = self.expr(&a.left, None);
                if let Some((base, setter)) = self.packed_field(&place) {
                    let t = place.ty.clone();
                    let value = self.expr_coerce(&a.right, &t);
                    return self.packed_store(base, setter, value, span);
                }
                if matches!(place.kind, ExprKind::Field(..))
                    && matches!(
                        self.shallow(&place.ty),
                        Ty::Model(_) | Ty::ModelList(..) | Ty::ModelMap(..) | Ty::ModelSet(..)
                    )
                {
                    self.error(
                        codes::IMMUTABLE_ASSIGN,
                        span,
                        "cannot reassign an owned `model!(owned ...)` field",
                    );
                    return err_expr(span);
                }
                if let Some(model_adt) = self.live_model_assign_target(&place)
                    && let Some(adt) = self.cx.adt(model_adt).cloned()
                {
                    let owned_child = adt.variants.first().and_then(|v| {
                        v.fields.iter().find(|f| match &f.ty {
                            Ty::Adt(child) => self.cx.def(*child).attrs.model,
                            Ty::Model(_)
                            | Ty::ModelList(..)
                            | Ty::ModelMap(..)
                            | Ty::ModelSet(..) => true,
                            _ => false,
                        })
                    });
                    if let Some(field) = owned_child {
                        self.push_diag(
                            Diagnostic::error(
                                codes::IMMUTABLE_ASSIGN,
                                span,
                                format!(
                                    "cannot whole-assign `#[model]` `{}` because field `{}` is an \
                                     owned child model or collection",
                                    adt.name, field.name
                                ),
                            )
                            .help(
                                "update scalar fields individually and mutate owned children or \
                                 collections through their own methods (`ModelList`, `ModelMap`, \
                                 `ModelSet`)",
                            ),
                        );
                        return err_expr(span);
                    }
                    if !adt.watches.is_empty() {
                        self.push_diag(
                            Diagnostic::error(
                                codes::IMMUTABLE_ASSIGN,
                                span,
                                format!(
                                    "cannot whole-assign `#[model]` `{}` because it declares \
                                     `watch(...)` revisions",
                                    adt.name
                                ),
                            )
                            .help(
                                "update fields individually inside `&mut self` methods so \
                                 `watch(...)` revisions stay consistent",
                            ),
                        );
                        return err_expr(span);
                    }
                }
                if !self.initialises(&place) {
                    self.check_mutable_place(&place);
                }
                let t = place.ty.clone();
                let value = self.expr_coerce(&a.right, &t);
                mk(
                    ExprKind::Assign(Box::new(place), Box::new(value)),
                    Ty::Unit,
                    span,
                )
            }
            syn::Expr::Tuple(t) => {
                if t.elems.is_empty() {
                    return unit(span);
                }
                let exp: Option<Vec<Ty>> =
                    expected.map(|x| self.shallow(x)).and_then(|x| match x {
                        Ty::Tuple(ts) if ts.len() == t.elems.len() => Some(ts),
                        _ => None,
                    });
                let elems: Vec<Expr> = t
                    .elems
                    .iter()
                    .enumerate()
                    .map(|(i, e)| match &exp {
                        Some(ts) => self.expr_coerce(e, &ts[i]),
                        None => self.expr(e, None),
                    })
                    .collect();
                let ty = Ty::Tuple(elems.iter().map(|e| e.ty.clone()).collect());
                mk(ExprKind::Tuple(elems), ty, span)
            }
            syn::Expr::Array(a) => {
                let elem_exp = expected.map(|x| self.shallow(x)).and_then(|x| match x {
                    Ty::Array(t, _) | Ty::Slice(t) => Some(*t),
                    _ => None,
                });
                let elem_ty = elem_exp.unwrap_or_else(|| self.vars.general());
                let elems: Vec<Expr> = a
                    .elems
                    .iter()
                    .map(|e| self.expr_coerce(e, &elem_ty))
                    .collect();
                let n = elems.len() as u32;
                mk(
                    ExprKind::Array(elems),
                    Ty::Array(Box::new(elem_ty), n),
                    span,
                )
            }
            syn::Expr::Repeat(r) => {
                let elem_exp = expected.map(|x| self.shallow(x)).and_then(|x| match x {
                    Ty::Array(t, _) | Ty::Slice(t) => Some(*t),
                    _ => None,
                });
                let elem_ty = elem_exp.unwrap_or_else(|| self.vars.general());
                let v = self.expr_coerce(&r.expr, &elem_ty);
                let self_ty = self.self_ty.clone();
                let Some(ConstValue::Int(n)) = self.cx.eval_const_expr(
                    self.module,
                    self_ty.as_ref(),
                    &r.len,
                    self.file,
                    Some(Ty::usize()),
                ) else {
                    return err_expr(span);
                };
                mk(
                    ExprKind::Repeat(Box::new(v), n as u32),
                    Ty::Array(Box::new(elem_ty), n as u32),
                    span,
                )
            }
            syn::Expr::Reference(r) => self.reference(r, expected),
            syn::Expr::Field(f) => self.field(f),
            syn::Expr::Index(i) => self.index(i),
            syn::Expr::Call(c) => self.call(c, expected),
            syn::Expr::MethodCall(m) => self.method_call(m, expected),
            syn::Expr::Struct(s) => self.struct_lit(s, expected),
            syn::Expr::Cast(c) => self.cast(c),
            syn::Expr::If(i) => self.if_expr(i, expected),
            syn::Expr::Match(m) => self.match_expr(m, expected),
            syn::Expr::Loop(l) => self.loop_expr(l, expected),
            syn::Expr::While(w) => self.while_expr(w),
            syn::Expr::ForLoop(f) => self.for_loop(f),
            syn::Expr::Break(b) => self.break_expr(b),
            syn::Expr::Continue(c) => {
                let label = c.label.as_ref().map(|l| l.ident.unraw().to_string());
                match self.find_label(label.as_deref(), span, true) {
                    Some(i) => {
                        let target = self.labels[i].continue_label.expect("loop label");
                        let jump = mk(ExprKind::Continue(target), Ty::Never, span);
                        self.with_exit_cleanups(Some(i), jump)
                    }
                    None => err_expr(span),
                }
            }
            syn::Expr::Return(r) => {
                let ret = self.ret_ty.clone();
                let value = match &r.expr {
                    Some(v) => Some(Box::new(self.expr_coerce(v, &ret))),
                    None => {
                        if !self.vars.unify(&ret, &Ty::Unit) {
                            self.mismatch(span, &ret, &Ty::Unit);
                        }
                        None
                    }
                };
                let jump = mk(ExprKind::Return(value), Ty::Never, span);
                self.with_exit_cleanups(None, jump)
            }
            syn::Expr::Try(t) => self.try_expr(t),
            syn::Expr::Macro(m) => self.macro_expr(&m.mac, expected, span),
            syn::Expr::Range(r) => self.range_expr(r, expected),
            syn::Expr::Closure(c) => self.closure_value(c, expected),
            syn::Expr::Let(_) => {
                self.error(
                    codes::LET_CHAIN,
                    span,
                    "`let` expressions are only supported directly in `if` and `while` conditions",
                );
                err_expr(span)
            }
            syn::Expr::Async(_) | syn::Expr::Await(_) => {
                self.error(
                    codes::ASYNC,
                    span,
                    "`async` is not supported in dynamic modules",
                );
                err_expr(span)
            }
            syn::Expr::RawAddr(_) => {
                self.error(codes::RAW_POINTER, span, "raw pointers are not supported");
                err_expr(span)
            }
            _ => {
                self.error(
                    codes::UNSUPPORTED_EXPR,
                    span,
                    "this expression is not supported in dynamic modules",
                );
                err_expr(span)
            }
        }
    }

    fn lit(&mut self, lit: &syn::Lit, expected: Option<&Ty>, span: Span) -> Expr {
        match lit {
            syn::Lit::Bool(b) => mk(ExprKind::Lit(Lit::Bool(b.value)), Ty::Bool, span),
            syn::Lit::Char(c) => mk(ExprKind::Lit(Lit::Char(c.value())), Ty::Char, span),
            syn::Lit::Byte(b) => mk(
                ExprKind::Lit(Lit::Int(b.value() as i128)),
                Ty::Int(IntTy::U8),
                span,
            ),
            syn::Lit::Str(s) => mk(
                ExprKind::Lit(Lit::Str(s.value())),
                Ty::Ref(false, Box::new(Ty::Str)),
                span,
            ),
            syn::Lit::Int(i) => {
                // A negative literal token (`-1` in a range pattern) parses as i128.
                let value: i128 = match i.base10_parse::<u128>() {
                    Ok(v) if v <= i128::MAX as u128 => v as i128,
                    _ if i.base10_parse::<i128>().is_ok() => {
                        i.base10_parse::<i128>().unwrap_or_default()
                    }
                    _ => {
                        self.error(
                            codes::LITERAL_OUT_OF_RANGE,
                            span,
                            "integer literal is too large",
                        );
                        return err_expr(span);
                    }
                };
                self.int_lit(value, i.suffix(), expected, span)
            }
            syn::Lit::Float(f) => {
                let value: f64 = match f.base10_parse() {
                    Ok(v) => v,
                    Err(_) => return err_expr(span),
                };
                let ty = match f.suffix() {
                    "f32" => Ty::Float(FloatTy::F32),
                    "f64" => Ty::Float(FloatTy::F64),
                    _ => match expected.map(|t| self.shallow(t)) {
                        Some(Ty::Float(k)) => Ty::Float(k),
                        _ => self.vars.float(),
                    },
                };
                mk(ExprKind::Lit(Lit::Float(value)), ty, span)
            }
            syn::Lit::ByteStr(b) => self.byte_string(b.value(), span),
            syn::Lit::CStr(_) => {
                self.push_diag(
                    Diagnostic::error(
                        codes::UNSUPPORTED_EXPR,
                        span,
                        "C string literals are not supported in dynamic modules",
                    )
                    .help("write the bytes as an array, e.g. `[b'a', b'b']`"),
                );
                err_expr(span)
            }
            _ => {
                self.error(codes::UNSUPPORTED_EXPR, span, "unsupported literal");
                err_expr(span)
            }
        }
    }

    pub fn int_lit(
        &mut self,
        value: i128,
        suffix: &str,
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        let ty = match suffix {
            "" => match expected.map(|t| self.shallow(t)) {
                Some(Ty::Int(k)) => Ty::Int(k),
                Some(Ty::Float(k)) => {
                    // Rust rejects `let x: f32 = 1;`; keep the integer type so
                    // the mismatch is reported at the coercion site.
                    let _ = k;
                    self.vars.int()
                }
                _ => self.vars.int(),
            },
            "f32" => {
                return mk(
                    ExprKind::Lit(Lit::Float(value as f64)),
                    Ty::Float(FloatTy::F32),
                    span,
                );
            }
            "f64" => {
                return mk(
                    ExprKind::Lit(Lit::Float(value as f64)),
                    Ty::Float(FloatTy::F64),
                    span,
                );
            }
            s => match IntTy::from_name(s) {
                Some(IntTy::I128 | IntTy::U128) => {
                    self.error(codes::I128, span, "128-bit integers are not supported");
                    return err_expr(span);
                }
                Some(k) => Ty::Int(k),
                None => {
                    self.error(
                        codes::UNSUPPORTED_EXPR,
                        span,
                        format!("unknown suffix `{s}`"),
                    );
                    return err_expr(span);
                }
            },
        };
        self.int_lits.push((span, value, ty.clone()));
        mk(ExprKind::Lit(Lit::Int(value)), ty, span)
    }

    // ------------------------------------------------------------ operators

    fn unary(&mut self, u: &syn::ExprUnary, expected: Option<&Ty>) -> Expr {
        let span = self.span(u);
        match u.op {
            syn::UnOp::Neg(_) => {
                // Fold negative literals so `-128i8` is in range.
                if let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Int(i),
                    ..
                }) = u.expr.as_ref()
                    && let Ok(v) = i.base10_parse::<u128>()
                    && v <= i128::MAX as u128
                {
                    let e = self.int_lit(-(v as i128), i.suffix(), expected, span);
                    if let Ty::Int(k) = self.shallow(&e.ty)
                        && !k.signed()
                    {
                        self.error(
                            codes::BAD_OPERANDS,
                            span,
                            format!("cannot apply unary operator `-` to type `{}`", k.name()),
                        );
                    }
                    return e;
                }
                if let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Float(f),
                    ..
                }) = u.expr.as_ref()
                {
                    let mut e = self.expr(&u.expr, expected);
                    if let ExprKind::Lit(Lit::Float(v)) = &mut e.kind {
                        *v = -*v;
                    }
                    let _ = f;
                    return e;
                }
                let e = self.expr(&u.expr, expected);
                let t = self.shallow(&e.ty);
                let e = match &t {
                    Ty::Extern(x) if !is_fixed(x) => match self.extern_neg(*x, e, span) {
                        Ok(e) => return e,
                        Err(e) => *e,
                    },
                    _ => e,
                };
                let e = match self.overloaded_unary("Neg", "neg", e, span) {
                    Ok(e) => return e,
                    Err(e) => *e,
                };
                let ok = match &t {
                    Ty::Int(k) => k.signed(),
                    Ty::Float(_) | Ty::Error => true,
                    Ty::Extern(x) => is_fixed(x),
                    _ => self.vars.is_numeric(&t),
                };
                if !ok {
                    let shown = self.show(&t);
                    self.error(
                        codes::BAD_OPERANDS,
                        span,
                        format!("cannot apply unary operator `-` to type `{shown}`"),
                    );
                }
                let ty = e.ty.clone();
                mk(ExprKind::Unary(UnOp::Neg, Box::new(e)), ty, span)
            }
            syn::UnOp::Not(_) => {
                let e = self.expr(&u.expr, expected);
                let t = self.shallow(&e.ty);
                let e = match self.overloaded_unary("Not", "not", e, span) {
                    Ok(e) => return e,
                    Err(e) => *e,
                };
                if !(matches!(t, Ty::Bool | Ty::Int(_) | Ty::Error) || self.vars.is_int_var(&t)) {
                    let shown = self.show(&t);
                    self.error(
                        codes::BAD_OPERANDS,
                        span,
                        format!("cannot apply unary operator `!` to type `{shown}`"),
                    );
                }
                let ty = e.ty.clone();
                mk(ExprKind::Unary(UnOp::Not, Box::new(e)), ty, span)
            }
            syn::UnOp::Deref(_) => {
                let e = self.expr(&u.expr, None);
                self.deref(e, span)
            }
            _ => {
                self.error(codes::UNSUPPORTED_EXPR, span, "unsupported operator");
                err_expr(span)
            }
        }
    }

    pub fn deref(&mut self, e: Expr, span: Span) -> Expr {
        match self.shallow(&e.ty) {
            Ty::Ref(_, inner) => mk(ExprKind::Deref(Box::new(e)), *inner, span),
            Ty::String => {
                // `*s` where `s: String` gives `str`; only valid under `&`.
                let e = self.autoref(e, false);
                mk(
                    ExprKind::Deref(Box::new(mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("String::as_str".into()),
                            args: vec![e],
                        },
                        Ty::Ref(false, Box::new(Ty::Str)),
                        span,
                    ))),
                    Ty::Str,
                    span,
                )
            }
            Ty::Cow(elem) => {
                // `*c` where `c: Cow<'static, [T]>` gives `[T]`; only valid under `&`.
                let e = self.autoref(e, false);
                let slice = self.cow_as_slice(e, (*elem).clone(), span);
                mk(ExprKind::Deref(Box::new(slice)), Ty::Slice(elem), span)
            }
            Ty::Error => err_expr(span),
            other => {
                let shown = self.show(&other);
                self.error(
                    codes::BAD_OPERANDS,
                    span,
                    format!("type `{shown}` cannot be dereferenced"),
                );
                err_expr(span)
            }
        }
    }

    fn binary(&mut self, b: &syn::ExprBinary, expected: Option<&Ty>) -> Expr {
        use syn::BinOp as B;
        let span = self.span(b);
        let (op, assign) = match b.op {
            B::Add(_) => (BinOp::Add, false),
            B::Sub(_) => (BinOp::Sub, false),
            B::Mul(_) => (BinOp::Mul, false),
            B::Div(_) => (BinOp::Div, false),
            B::Rem(_) => (BinOp::Rem, false),
            B::BitAnd(_) => (BinOp::BitAnd, false),
            B::BitOr(_) => (BinOp::BitOr, false),
            B::BitXor(_) => (BinOp::BitXor, false),
            B::Shl(_) => (BinOp::Shl, false),
            B::Shr(_) => (BinOp::Shr, false),
            B::Eq(_) => (BinOp::Eq, false),
            B::Ne(_) => (BinOp::Ne, false),
            B::Lt(_) => (BinOp::Lt, false),
            B::Le(_) => (BinOp::Le, false),
            B::Gt(_) => (BinOp::Gt, false),
            B::Ge(_) => (BinOp::Ge, false),
            B::AddAssign(_) => (BinOp::Add, true),
            B::SubAssign(_) => (BinOp::Sub, true),
            B::MulAssign(_) => (BinOp::Mul, true),
            B::DivAssign(_) => (BinOp::Div, true),
            B::RemAssign(_) => (BinOp::Rem, true),
            B::BitAndAssign(_) => (BinOp::BitAnd, true),
            B::BitOrAssign(_) => (BinOp::BitOr, true),
            B::BitXorAssign(_) => (BinOp::BitXor, true),
            B::ShlAssign(_) => (BinOp::Shl, true),
            B::ShrAssign(_) => (BinOp::Shr, true),
            B::And(_) | B::Or(_) => {
                let l = self.expr_coerce(&b.left, &Ty::Bool);
                let r = self.expr_coerce(&b.right, &Ty::Bool);
                let op = if matches!(b.op, B::And(_)) {
                    LogicOp::And
                } else {
                    LogicOp::Or
                };
                return mk(
                    ExprKind::Logic(op, Box::new(l), Box::new(r)),
                    Ty::Bool,
                    span,
                );
            }
            _ => {
                self.error(codes::UNSUPPORTED_EXPR, span, "unsupported operator");
                return err_expr(span);
            }
        };
        if assign {
            let place = self.expr(&b.left, None);
            let lt = self.shallow(&place.ty);
            if matches!(lt, Ty::String) && op == BinOp::Add {
                let recv = self.autoref(place, true);
                let rhs = self.expr_coerce(&b.right, &Ty::Ref(false, Box::new(Ty::Str)));
                return mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("String::push_str".into()),
                        args: vec![recv, rhs],
                    },
                    Ty::Unit,
                    span,
                );
            }
            self.check_mutable_place(&place);
            if self.overloadable(&lt) {
                let r = self.expr(&b.right, None);
                match self.overloaded_binary(op, true, place, r, span) {
                    Ok(e) => return e,
                    Err(operands) => return err_expr(operands.0.span),
                }
            }
            if let Ty::Extern(x) = &lt
                && is_fixed(x)
                && !matches!(op, BinOp::Add | BinOp::Sub)
            {
                let _ = self.expr(&b.right, None);
                self.error(
                    codes::BAD_OPERANDS,
                    span,
                    format!("cannot apply `{op:?}=` to `Fixed`"),
                );
                return err_expr(span);
            }
            // `x op= y` on a described value type through its native
            // `OpAssign` impl, which updates the place as native does.
            let place = if let Ty::Extern(x) = &lt
                && !is_fixed(x)
                && self.packed_field(&place).is_none()
            {
                let r = self.expr(&b.right, None);
                let r = self.auto_deref_operand(r);
                match self.extern_operator(op, true, *x, place, r, span) {
                    Ok(e) => return e,
                    Err(operands) => {
                        let (place, r) = *operands;
                        self.check_arith(op, &place.ty, &r.ty, span);
                        return err_expr(span);
                    }
                }
            } else {
                place
            };
            let rhs = if matches!(op, BinOp::Shl | BinOp::Shr) {
                self.expr(&b.right, None)
            } else {
                let t = place.ty.clone();
                // `x += &y` is valid for primitive operands.
                let r = self.expr(&b.right, None);
                let r = self.auto_deref_operand(r);
                self.coerce(r, &t)
            };
            self.check_arith(op, &place.ty, &rhs.ty, span);
            if let Some((base, setter)) = self.packed_field(&place) {
                let t = place.ty.clone();
                let value = mk(
                    ExprKind::Binary(op, Box::new(place), Box::new(rhs)),
                    t,
                    span,
                );
                return self.packed_store(base, setter, value, span);
            }
            return mk(
                ExprKind::AssignOp(op, Box::new(place), Box::new(rhs)),
                Ty::Unit,
                span,
            );
        }
        if op.is_comparison() {
            let l = self.compared(&b.left, None);
            let lt = self.shallow(&l.ty);
            // A literal on the right takes the referenced type (`*x > 5` with `x: &&i32`).
            let is_lit = matches!(peel_paren(&b.right), syn::Expr::Lit(_))
                || matches!(peel_paren(&b.right), syn::Expr::Unary(u) if matches!(*u.expr, syn::Expr::Lit(_)));
            let exp = if is_lit {
                let mut t = lt;
                while let Ty::Ref(_, inner) = t {
                    t = self.shallow(&inner);
                }
                t
            } else {
                lt
            };
            let r = self.compared(&b.right, Some(&exp));
            return self.comparison(op, l, r, span);
        }
        let exp = expected
            .map(|t| self.shallow(t))
            .filter(|t| t.is_numeric() || matches!(t, Ty::Extern(_)));
        let l = self.expr(&b.left, None);
        let lt = self.shallow(&l.ty);
        if let Some(exp) = &exp
            && (self.vars.is_int_var(&lt) || self.vars.is_float_var(&lt))
        {
            self.vars.unify(&lt, exp);
        }
        let lt = self.shallow(&l.ty);
        if matches!(lt, Ty::String) && op == BinOp::Add {
            // `{ let mut s = l; s.push_str(rhs); s }`
            let rhs = self.expr_coerce(&b.right, &Ty::Ref(false, Box::new(Ty::Str)));
            let tmp = self.new_local("<concat>", Ty::String, true, span);
            let local = || mk(ExprKind::Local(tmp), Ty::String, span);
            let push = mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic("String::push_str".into()),
                    args: vec![
                        mk(
                            ExprKind::Ref(true, Box::new(local())),
                            Ty::Ref(true, Box::new(Ty::String)),
                            span,
                        ),
                        rhs,
                    ],
                },
                Ty::Unit,
                span,
            );
            let bind = Pat {
                kind: PatKind::Binding {
                    local: tmp,
                    by_ref: None,
                    sub: None,
                },
                ty: Ty::String,
                span,
            };
            return mk(
                ExprKind::Block(Block {
                    stmts: vec![
                        Stmt::Let {
                            pat: bind,
                            init: Some(l),
                            otherwise: None,
                        },
                        Stmt::Expr(push),
                    ],
                    tail: Some(Box::new(local())),
                }),
                Ty::String,
                span,
            );
        }
        if matches!(op, BinOp::Shl | BinOp::Shr) {
            let r = self.expr(&b.right, None);
            self.check_arith(op, &l.ty, &r.ty, span);
            let ty = l.ty.clone();
            return mk(ExprKind::Binary(op, Box::new(l), Box::new(r)), ty, span);
        }
        // Peel matching references (`&i32 + i32` is valid Rust).
        let l = self.auto_deref_operand(l);
        let lt = l.ty.clone();
        let r = self.expr(&b.right, None);
        let r = self.auto_deref_operand(r);
        let rt = self.shallow(&r.ty);
        let (l, r) = if let Ty::Extern(x) = self.shallow(&lt)
            && (self.vars.is_int_var(&rt)
                || matches!(rt, Ty::Int(_))
                || matches!(&rt, Ty::Extern(_)) && !is_fixed(&x))
        {
            match self.extern_operator(op, false, x, l, r, span) {
                Ok(e) => return e,
                Err(operands) => *operands,
            }
        } else {
            (l, r)
        };
        let (l, r) = match self.overloaded_binary(op, false, l, r, span) {
            Ok(e) => return e,
            Err(operands) => *operands,
        };
        let r = self.coerce(r, &lt);
        self.check_arith(op, &l.ty, &r.ty, span);
        let ty = l.ty.clone();
        mk(ExprKind::Binary(op, Box::new(l), Box::new(r)), ty, span)
    }

    /// `native_value op rhs` through the native impl whose right-hand side
    /// is an integer (`impl Mul<i32> for Fixed`) or the right operand's
    /// described type; with `assign`, `place op= rhs` through the
    /// `OpAssign` impl. The operands back when there is none.
    fn extern_operator(
        &mut self,
        op: BinOp,
        assign: bool,
        x: crate::thir::ty::ExternTy,
        l: Expr,
        r: Expr,
        span: Span,
    ) -> Result<Expr, Box<(Expr, Expr)>> {
        use mirui_schema::api::{CallableRef, TyRef};
        let trait_name = match op {
            BinOp::Add => "Add",
            BinOp::Sub => "Sub",
            BinOp::Mul => "Mul",
            BinOp::Div => "Div",
            BinOp::Rem => "Rem",
            BinOp::BitAnd => "BitAnd",
            BinOp::BitOr => "BitOr",
            BinOp::BitXor => "BitXor",
            _ => return Err(Box::new((l, r))),
        };
        let assign_name;
        let trait_name = if assign {
            assign_name = format!("{trait_name}Assign");
            assign_name.as_str()
        } else {
            trait_name
        };
        let rt = self.shallow(&r.ty);
        let rhs_extern = match &rt {
            Ty::Extern(y) => Some(y.desc.name),
            _ => None,
        };
        let is_int = |t: &TyRef| {
            matches!(
                t,
                TyRef::I8
                    | TyRef::I16
                    | TyRef::I32
                    | TyRef::I64
                    | TyRef::Isize
                    | TyRef::U8
                    | TyRef::U16
                    | TyRef::U32
                    | TyRef::U64
                    | TyRef::Usize
            )
        };
        let Some(entry) = self
            .cx
            .catalog
            .find_callable(x.namespace, &mut |c| match c {
                CallableRef::Method { owner, item } => {
                    owner.trait_name == Some(trait_name)
                        && matches!(&owner.self_ty, TyRef::Named(p) if p.name == x.desc.name)
                        && item.params.len() == 1
                        && match rhs_extern {
                            Some(name) => {
                                matches!(&item.params[0].ty, TyRef::Named(p) if p.name == name)
                            }
                            None => is_int(&item.params[0].ty),
                        }
                }
                _ => false,
            })
        else {
            return Err(Box::new((l, r)));
        };
        let CallableRef::Method { item, .. } = entry.item else {
            return Err(Box::new((l, r)));
        };
        let rhs = self.cx.ty_from_ref(&item.params[0].ty, span);
        let r = self.coerce(r, &rhs);
        let ret = self.cx.ty_from_ref(&item.ret, span);
        let l = if assign { self.reborrow(l, true) } else { l };
        Ok(mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace: entry.namespace,
                    id: entry.id.unwrap_or(0),
                    item: entry.item,
                },
                args: vec![l, r],
            },
            ret,
            span,
        ))
    }

    /// `-value` of a described type through its native `Neg` impl; the
    /// operand back when there is none.
    fn extern_neg(
        &mut self,
        x: crate::thir::ty::ExternTy,
        e: Expr,
        span: Span,
    ) -> Result<Expr, Box<Expr>> {
        use mirui_schema::api::{CallableRef, TyRef};
        let Some(entry) = self
            .cx
            .catalog
            .find_callable(x.namespace, &mut |c| match c {
                CallableRef::Method { owner, item } => {
                    owner.trait_name == Some("Neg")
                        && matches!(&owner.self_ty, TyRef::Named(p) if p.name == x.desc.name)
                        && item.params.is_empty()
                }
                _ => false,
            })
        else {
            return Err(Box::new(e));
        };
        let CallableRef::Method { item, .. } = entry.item else {
            return Err(Box::new(e));
        };
        let ret = self.cx.ty_from_ref(&item.ret, span);
        Ok(mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace: entry.namespace,
                    id: entry.id.unwrap_or(0),
                    item: entry.item,
                },
                args: vec![e],
            },
            ret,
            span,
        ))
    }

    fn auto_deref_operand(&mut self, e: Expr) -> Expr {
        match self.shallow(&e.ty) {
            Ty::Ref(_, inner)
                if self.vars.is_numeric(&inner) || matches!(*inner, Ty::Bool | Ty::Char) =>
            {
                let span = e.span;
                mk(ExprKind::Deref(Box::new(e)), *inner, span)
            }
            _ => e,
        }
    }

    fn check_arith(&mut self, op: BinOp, lt: &Ty, rt: &Ty, span: Span) {
        let l = self.shallow(lt);
        let r = self.shallow(rt);
        if l.is_error() || r.is_error() {
            return;
        }
        let int_l = self.vars.is_integral(&l);
        let int_r = self.vars.is_integral(&r);
        let ok = match op {
            BinOp::Shl | BinOp::Shr => int_l && int_r,
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => int_l || matches!(l, Ty::Bool),
            _ => {
                self.vars.is_numeric(&l)
                    || matches!(&l, Ty::Extern(x) if is_fixed(x) && op != BinOp::Rem)
            }
        };
        if !ok {
            let (ls, rs) = (self.show(&l), self.show(&r));
            self.push_diag(
                Diagnostic::error(
                    codes::BAD_OPERANDS,
                    span,
                    format!("cannot apply `{}` to `{ls}` and `{rs}`", op.symbol()),
                )
                .note("operator traits are not implementable in dynamic modules; call a method instead"),
            );
        }
    }

    /// `==`, `<`, ... on any comparable type.
    pub fn comparison(&mut self, op: BinOp, l: Expr, r: Expr, span: Span) -> Expr {
        let l = self.auto_deref_operand(l);
        let r = self.auto_deref_operand(r);
        let lt = self.shallow(&l.ty);
        let rt = self.shallow(&r.ty);
        // `Fixed` against an `i32`, as the native `PartialOrd<i32>` impls
        // compare.
        let fixed = |t: &Ty| matches!(t, Ty::Extern(x) if is_fixed(x));
        let int = |cx: &Self, t: &Ty| *t == Ty::Int(IntTy::I32) || cx.vars.is_int_var(t);
        if fixed(&lt) && int(self, &rt) {
            return self.fixed_int_comparison(op, l, r, false, span);
        }
        if int(self, &lt) && fixed(&rt) {
            return self.fixed_int_comparison(op, l, r, true, span);
        }
        // Strings: compare as `&str`.
        let is_strish = |t: &Ty| {
            matches!(t, Ty::String)
                || matches!(t, Ty::Ref(_, i) if matches!(**i, Ty::Str | Ty::String))
                || matches!(t, Ty::Str)
        };
        if is_strish(&lt) && is_strish(&rt) {
            let l = self.as_str_ref(l);
            let r = self.as_str_ref(r);
            let cmp = mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic("str::__compare".into()),
                    args: vec![l, r],
                },
                Ty::Int(IntTy::I32),
                span,
            );
            let zero = mk(ExprKind::Lit(Lit::Int(0)), Ty::Int(IntTy::I32), span);
            return mk(
                ExprKind::Binary(op, Box::new(cmp), Box::new(zero)),
                Ty::Bool,
                span,
            );
        }
        // A slice equals a slice, an array, a `Vec`, or a `Cow<'static, [T]>` of the same elements.
        let seq = |t: &Ty| match t {
            Ty::Ref(_, t) => matches!(**t, Ty::Slice(_) | Ty::Array(..) | Ty::Vec(_) | Ty::Cow(_)),
            t => matches!(t, Ty::Slice(_) | Ty::Array(..) | Ty::Vec(_) | Ty::Cow(_)),
        };
        let slice = |t: &Ty| match t {
            Ty::Ref(_, t) => matches!(**t, Ty::Slice(_) | Ty::Cow(_)),
            t => matches!(t, Ty::Slice(_) | Ty::Cow(_)),
        };
        if matches!(op, BinOp::Eq | BinOp::Ne) && seq(&lt) && seq(&rt) && (slice(&lt) || slice(&rt))
        {
            let eq = self.slice_eq(l, r, span);
            return if op == BinOp::Ne {
                mk(ExprKind::Unary(UnOp::Not, Box::new(eq)), Ty::Bool, span)
            } else {
                eq
            };
        }
        // Peel equal reference depth.
        let (l, r) = self.peel_pair(l, r);
        let r = self.coerce(r, &l.ty.clone());
        let t = self.shallow(&l.ty);
        let primitive = matches!(
            t,
            Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Float(_) | Ty::Unit | Ty::Error
        ) || self.vars.is_numeric(&t)
            || matches!(&t, Ty::Extern(x) if is_fixed(x))
            || matches!(&t, Ty::FnPtr(..));
        if primitive {
            return mk(
                ExprKind::Binary(op, Box::new(l), Box::new(r)),
                Ty::Bool,
                span,
            );
        }
        match &t {
            Ty::Extern(x) => {
                use mirui_schema::api::Derives;
                let (derive, trait_name) = match op {
                    BinOp::Eq | BinOp::Ne => (Derives::PARTIAL_EQ, "PartialEq"),
                    _ => (Derives::PARTIAL_ORD, "PartialOrd"),
                };
                // Through the described `eq` / `ne` / `lt` / .., derived or
                // implemented by hand (`!=` through `eq` when `ne` is not
                // described); a fieldless enum deriving without them
                // compares its tag.
                let x = *x;
                let find = |cx: &mut Self, name: &str| {
                    cx.cx.catalog.find_callable(x.namespace, &mut |c| {
                        matches!(c, mirui_schema::api::CallableRef::Method { owner, item }
                            if owner.trait_name == Some(trait_name)
                                && matches!(&owner.self_ty,
                                    mirui_schema::api::TyRef::Named(p) if p.name == x.desc.name)
                                && item.name == name
                                // `other: &Self`, not another overload.
                                && matches!(item.params, [p] if matches!(&p.ty,
                                    mirui_schema::api::TyRef::Ref(mirui_schema::api::TyRef::Named(t))
                                    | mirui_schema::api::TyRef::Named(t) if t.name == x.desc.name)))
                    })
                };
                let name = match op {
                    BinOp::Eq => "eq",
                    BinOp::Ne => "ne",
                    BinOp::Lt => "lt",
                    BinOp::Le => "le",
                    BinOp::Gt => "gt",
                    _ => "ge",
                };
                let (entry, negate) = match find(self, name) {
                    Some(entry) => (Some(entry), false),
                    None if op == BinOp::Ne => (find(self, "eq"), true),
                    None => (None, false),
                };
                if let Some(entry) = entry {
                    let by_ref = |e: Expr| {
                        let (ty, span) = (Ty::Ref(false, Box::new(e.ty.clone())), e.span);
                        mk(ExprKind::Ref(false, Box::new(e)), ty, span)
                    };
                    let call = mk(
                        ExprKind::Call {
                            callee: Callee::Native {
                                namespace: entry.namespace,
                                id: entry.id.unwrap_or(0),
                                item: entry.item,
                            },
                            // A native `&Self` parameter crosses as the value.
                            args: vec![by_ref(l), r],
                        },
                        Ty::Bool,
                        span,
                    );
                    return if negate {
                        mk(ExprKind::Unary(UnOp::Not, Box::new(call)), Ty::Bool, span)
                    } else {
                        call
                    };
                }
                if derive == Derives::PARTIAL_EQ && x.desc.derives.contains(derive) {
                    return mk(
                        ExprKind::Binary(op, Box::new(l), Box::new(r)),
                        Ty::Bool,
                        span,
                    );
                }
                let shown = self.show(&t);
                self.error(
                    codes::BAD_OPERANDS,
                    span,
                    format!("`{}` is not supported on `{shown}`", op.symbol()),
                );
                err_expr(span)
            }
            Ty::Adt(_) | Ty::Generic(..) | Ty::Opaque(_) => self.trait_comparison(op, l, r, span),
            Ty::Tuple(ts) if !ts.is_empty() && !matches!(op, BinOp::Eq | BinOp::Ne) => {
                self.tuple_ordering(op, l, r, ts.len(), span)
            }
            Ty::Option(_) | Ty::Result(..) | Ty::Tuple(_) | Ty::Array(..) => {
                if matches!(op, BinOp::Eq | BinOp::Ne) {
                    let eq = self.structural_eq(l, r, span);
                    if op == BinOp::Ne {
                        mk(ExprKind::Unary(UnOp::Not, Box::new(eq)), Ty::Bool, span)
                    } else {
                        eq
                    }
                } else {
                    let shown = self.show(&t);
                    self.error(
                        codes::BAD_OPERANDS,
                        span,
                        format!("ordering comparison `{}` is not supported on `{shown}`; compare the fields", op.symbol()),
                    );
                    err_expr(span)
                }
            }
            _ => {
                let shown = self.show(&t);
                self.error(
                    codes::BAD_OPERANDS,
                    span,
                    format!("cannot compare values of type `{shown}`"),
                );
                err_expr(span)
            }
        }
    }

    fn peel_pair(&mut self, mut l: Expr, mut r: Expr) -> (Expr, Expr) {
        loop {
            let lt = self.shallow(&l.ty);
            let rt = self.shallow(&r.ty);
            match (lt, rt) {
                (Ty::Ref(_, a), Ty::Ref(_, b)) => {
                    let (ls, rs) = (l.span, r.span);
                    l = mk(ExprKind::Deref(Box::new(l)), *a, ls);
                    r = mk(ExprKind::Deref(Box::new(r)), *b, rs);
                }
                _ => return (l, r),
            }
        }
    }

    pub fn as_str_ref(&mut self, e: Expr) -> Expr {
        let span = e.span;
        match self.shallow(&e.ty) {
            Ty::String => {
                let r = mk(
                    ExprKind::Ref(false, Box::new(e)),
                    Ty::Ref(false, Box::new(Ty::String)),
                    span,
                );
                self.coerce(r, &Ty::Ref(false, Box::new(Ty::Str)))
            }
            Ty::Str => mk(
                ExprKind::Ref(false, Box::new(e)),
                Ty::Ref(false, Box::new(Ty::Str)),
                span,
            ),
            _ => self.coerce(e, &Ty::Ref(false, Box::new(Ty::Str))),
        }
    }

    fn trait_comparison(&mut self, op: BinOp, l: Expr, r: Expr, span: Span) -> Expr {
        let t = self.shallow(&l.ty);
        let (method, negate) = match op {
            BinOp::Eq => ("eq", false),
            BinOp::Ne => ("eq", true),
            BinOp::Lt => ("lt", false),
            BinOp::Le => ("le", false),
            BinOp::Gt => ("gt", false),
            BinOp::Ge => ("ge", false),
            _ => unreachable!(),
        };
        let Some((item, _tr)) = self.cx.trait_item(&t, method) else {
            let shown = self.show(&t);
            let tr = if method == "eq" {
                "PartialEq"
            } else {
                "PartialOrd"
            };
            self.push_diag(
                Diagnostic::error(
                    codes::BAD_OPERANDS,
                    span,
                    format!("`{}` needs `{tr}` on `{shown}`", op.symbol()),
                )
                .help(self.comparison_help(&t, tr)),
            );
            return err_expr(span);
        };
        let id = self.method_instance(item, t.clone());
        let lr = self.autoref(l, false);
        let rr = self.autoref(r, false);
        let call = mk(
            ExprKind::Call {
                callee: Callee::Fn(id),
                args: vec![lr, rr],
            },
            Ty::Bool,
            span,
        );
        if negate {
            mk(ExprKind::Unary(UnOp::Not, Box::new(call)), Ty::Bool, span)
        } else {
            call
        }
    }

    pub fn autoref(&mut self, e: Expr, mutable: bool) -> Expr {
        let span = e.span;
        let ty = Ty::Ref(mutable, Box::new(e.ty.clone()));
        if mutable {
            self.check_mutable_place(&e);
        }
        mk(ExprKind::Ref(mutable, Box::new(e)), ty, span)
    }

    /// Element-wise `==` for `Option`, `Result`, tuples and arrays.
    /// `l op r` for a `Fixed` and an `i32` (the `i32` on the left when
    /// `int_left`), exact as the native impls compare: an integer beyond
    /// the `Fixed` range is greater (or less) than every value, the others
    /// compare as `Fixed`.
    fn fixed_int_comparison(
        &mut self,
        op: BinOp,
        l: Expr,
        r: Expr,
        int_left: bool,
        span: Span,
    ) -> Expr {
        let i32_ty = Ty::Int(IntTy::I32);
        let (l, r) = if int_left {
            (self.coerce(l, &i32_ty), r)
        } else {
            (l, self.coerce(r, &i32_ty))
        };
        let fixed_ty = if int_left { r.ty.clone() } else { l.ty.clone() };
        let Ty::Extern(x) = self.shallow(&fixed_ty) else {
            unreachable!("one operand is `Fixed`");
        };
        let a = self.fresh_ident("l");
        let b = self.fresh_ident("r");
        let (s1, la) = self.temp_stmt(&a, l, false);
        let (s2, lb) = self.temp_stmt(&b, r, false);
        let (fl, il) = if int_left { (lb, la) } else { (la, lb) };
        let local = |id: LocalId, ty: &Ty| mk(ExprKind::Local(id), ty.clone(), span);
        let int_lit = |v: i128| mk(ExprKind::Lit(Lit::Int(v)), Ty::Int(IntTy::I32), span);
        let boolean = |v: bool| mk(ExprKind::Lit(Lit::Bool(v)), Ty::Bool, span);
        // The ordering of the `Fixed` against the integer when the integer
        // is out of range: `Less` above it, `Greater` below.
        let holds = |fixed_less: bool| {
            let (less, greater) = if int_left {
                (!fixed_less, fixed_less)
            } else {
                (fixed_less, !fixed_less)
            };
            match op {
                BinOp::Lt | BinOp::Le => less,
                BinOp::Gt | BinOp::Ge => greater,
                BinOp::Ne => true,
                _ => false,
            }
        };
        let converted = self.described_into(local(il, &i32_ty), &x, span);
        let (cl, cr) = if int_left {
            (converted, local(fl, &fixed_ty))
        } else {
            (local(fl, &fixed_ty), converted)
        };
        let in_range = mk(
            ExprKind::Binary(op, Box::new(cl), Box::new(cr)),
            Ty::Bool,
            span,
        );
        let below = mk(
            ExprKind::Binary(
                BinOp::Lt,
                Box::new(local(il, &i32_ty)),
                Box::new(int_lit(-32768)),
            ),
            Ty::Bool,
            span,
        );
        let above = mk(
            ExprKind::Binary(
                BinOp::Gt,
                Box::new(local(il, &i32_ty)),
                Box::new(int_lit(32767)),
            ),
            Ty::Bool,
            span,
        );
        let inner = mk(
            ExprKind::If {
                cond: Box::new(below),
                then: Box::new(boolean(holds(false))),
                otherwise: Some(Box::new(in_range)),
            },
            Ty::Bool,
            span,
        );
        let value = mk(
            ExprKind::If {
                cond: Box::new(above),
                then: Box::new(boolean(holds(true))),
                otherwise: Some(Box::new(inner)),
            },
            Ty::Bool,
            span,
        );
        mk(
            ExprKind::Block(Block {
                stmts: vec![s1, s2],
                tail: Some(Box::new(value)),
            }),
            Ty::Bool,
            span,
        )
    }

    /// An operand of a comparison: `a[lo..hi]` compares the sub-slice it
    /// borrows.
    fn compared(&mut self, e: &syn::Expr, expected: Option<&Ty>) -> Expr {
        match peel_paren(e) {
            syn::Expr::Index(ix) if matches!(ix.index.as_ref(), syn::Expr::Range(_)) => {
                let syn::Expr::Range(range) = ix.index.as_ref() else {
                    unreachable!()
                };
                let span = self.span(ix);
                self.sub_slice(&ix.expr, range, false, span)
            }
            _ => self.expr(e, expected),
        }
    }

    /// `l == r` for a slice and a slice, an array or a `Vec`: the same
    /// length and equal elements.
    fn slice_eq(&mut self, l: Expr, r: Expr, span: Span) -> Expr {
        let a = self.fresh_ident("l");
        let b = self.fresh_ident("r");
        self.scopes.push(Vec::new());
        let by_ref = |cx: &mut Self, e: Expr| match cx.shallow(&e.ty) {
            Ty::Ref(..) => e,
            _ => cx.autoref(e, false),
        };
        let lr = by_ref(self, l);
        let rr = by_ref(self, r);
        let (s1, _) = self.temp_stmt(&a, lr, false);
        let (s2, _) = self.temp_stmt(&b, rr, false);
        let sp = proc_macro2::Span::call_site();
        let body: syn::Expr = syn::parse_quote_spanned!(sp=> {
            let mut eq = (*#a).len() == (*#b).len();
            let mut i = 0usize;
            while eq && i < (*#a).len() {
                if (*#a)[i] != (*#b)[i] { eq = false; }
                i += 1;
            }
            eq
        });
        let v = self.expr(&body, Some(&Ty::Bool));
        self.scopes.pop();
        mk(
            ExprKind::Block(Block {
                stmts: vec![s1, s2],
                tail: Some(Box::new(v)),
            }),
            Ty::Bool,
            span,
        )
    }

    fn structural_eq(&mut self, l: Expr, r: Expr, span: Span) -> Expr {
        let t = self.shallow(&l.ty);
        let a = self.fresh_ident("l");
        let b = self.fresh_ident("r");
        self.scopes.push(Vec::new());
        let lr = self.autoref(l, false);
        let rr = self.autoref(r, false);
        let (s1, _) = self.temp_stmt(&a, lr, false);
        let (s2, _) = self.temp_stmt(&b, rr, false);
        let sp = proc_macro2::Span::call_site();
        let body: syn::Expr = match &t {
            Ty::Option(_) => syn::parse_quote_spanned!(sp=> match (#a, #b) {
                (Some(x), Some(y)) => *x == *y,
                (None, None) => true,
                _ => false,
            }),
            Ty::Result(..) => syn::parse_quote_spanned!(sp=> match (#a, #b) {
                (Ok(x), Ok(y)) => *x == *y,
                (Err(x), Err(y)) => *x == *y,
                _ => false,
            }),
            Ty::Tuple(ts) => {
                let idx = (0..ts.len()).map(syn::Index::from);
                syn::parse_quote_spanned!(sp=> true #(&& (*#a).#idx == (*#b).#idx)*)
            }
            Ty::Array(_, n) => {
                let n = *n as usize;
                syn::parse_quote_spanned!(sp=> {
                    let mut eq = true;
                    let mut i = 0usize;
                    while i < #n {
                        if (*#a)[i] != (*#b)[i] { eq = false; break; }
                        i += 1;
                    }
                    eq
                })
            }
            _ => unreachable!(),
        };
        let v = self.expr(&body, Some(&Ty::Bool));
        self.scopes.pop();
        mk(
            ExprKind::Block(Block {
                stmts: vec![s1, s2],
                tail: Some(Box::new(v)),
            }),
            Ty::Bool,
            span,
        )
    }

    // ------------------------------------------------------------ places

    /// A read of a packed native value's field (see [`Self::field`]): its
    /// base place and the field's setter.
    fn packed_field(
        &self,
        e: &Expr,
    ) -> Option<(
        Expr,
        mirui_schema::api::CatalogEntry<mirui_schema::api::CallableRef>,
    )> {
        let ExprKind::Call {
            callee:
                Callee::Native {
                    item: mirui_schema::api::CallableRef::Method { item, .. },
                    ..
                },
            args,
        } = &e.kind
        else {
            return None;
        };
        let [arg] = args.as_slice() else {
            return None;
        };
        // An opaque handle's getter borrows its receiver.
        let base = match (self.shallow(&arg.ty), &arg.kind) {
            (Ty::Ref(..), ExprKind::Ref(_, base)) => (**base).clone(),
            (Ty::Ref(_, inner), _) => {
                // A reborrowed `&mut` local reads as shared; its own type
                // decides whether the field can be written.
                let mut arg = arg.clone();
                if let ExprKind::Local(id) = arg.kind {
                    arg.ty = self.locals[id.0 as usize].ty.clone();
                }
                mk(ExprKind::Deref(Box::new(arg)), *inner, e.span)
            }
            _ => arg.clone(),
        };
        let Ty::Extern(x) = self.shallow(&base.ty) else {
            return None;
        };
        match x.desc.kind {
            mirui_schema::api::TypeKind::Packed { fields, .. } => {
                if !fields.iter().any(|f| f.name == item.name) {
                    return None;
                }
            }
            mirui_schema::api::TypeKind::Opaque { .. } => {
                self.handle_field(&x, item.name)?;
            }
            _ => return None,
        }
        let setter = self.cx.extern_method(&x, &format!("set_{}", item.name))?;
        Some((base, setter))
    }

    /// The getter of an opaque handle's `pub` field `name`: a `&self`
    /// method without parameters next to a `set_{name}` setter.
    pub(super) fn handle_field(
        &self,
        x: &ExternTy,
        name: &str,
    ) -> Option<mirui_schema::api::CatalogEntry<mirui_schema::api::CallableRef>> {
        let getter = self.cx.extern_method(x, name)?;
        let mirui_schema::api::CallableRef::Method { item, .. } = getter.item else {
            return None;
        };
        if item.receiver != mirui_schema::api::Receiver::Ref || !item.params.is_empty() {
            return None;
        }
        self.cx.extern_method(x, &format!("set_{name}"))?;
        Some(getter)
    }

    /// `base.field = value` on a packed native value: its setter, which
    /// writes the whole value back to `base`.
    fn packed_store(
        &mut self,
        base: Expr,
        setter: mirui_schema::api::CatalogEntry<mirui_schema::api::CallableRef>,
        value: Expr,
        span: Span,
    ) -> Expr {
        // The implicit receiver covers only the place. The native call
        // covers the entire write, including any read on its right side.
        let recv = self.autoref(base, true);
        mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace: setter.namespace,
                    id: setter.id.unwrap_or(0),
                    item: setter.item,
                },
                args: vec![recv, value],
            },
            Ty::Unit,
            span,
        )
    }

    /// Lexicographic `<`, `<=`, `>`, `>=` on tuples, as the standard
    /// library chains it: the first unequal element decides with the
    /// strict operator; the last one with `op` itself.
    fn tuple_ordering(&mut self, op: BinOp, l: Expr, r: Expr, n: usize, span: Span) -> Expr {
        let sp = proc_macro2::Span::call_site();
        let a = self.fresh_ident("lhs");
        let b = self.fresh_ident("rhs");
        let tok = |op: BinOp| -> proc_macro2::TokenStream {
            match op {
                BinOp::Lt => quote::quote!(<),
                BinOp::Le => quote::quote!(<=),
                BinOp::Gt => quote::quote!(>),
                _ => quote::quote!(>=),
            }
        };
        let strict = tok(if matches!(op, BinOp::Lt | BinOp::Le) {
            BinOp::Lt
        } else {
            BinOp::Gt
        });
        let last = syn::Index::from(n - 1);
        let full = tok(op);
        let mut body = quote::quote_spanned!(sp=> #a.#last #full #b.#last);
        for i in (0..n - 1).rev() {
            let i = syn::Index::from(i);
            body = quote::quote_spanned!(sp=>
                if #a.#i != #b.#i { #a.#i #strict #b.#i } else { #body });
        }
        let body: syn::Expr = match syn::parse2(body) {
            Ok(b) => b,
            Err(e) => {
                self.error(
                    codes::UNSUPPORTED_EXPR,
                    span,
                    format!("internal expansion error: {e}"),
                );
                return err_expr(span);
            }
        };
        self.with_bindings(
            vec![(a, l, false), (b, r, false)],
            &body,
            Some(&Ty::Bool),
            span,
        )
    }

    pub fn check_mutable_place(&mut self, e: &Expr) {
        if let Some(msg) = self.immutable_reason(e) {
            self.error(codes::IMMUTABLE_ASSIGN, e.span, msg);
        }
    }

    fn loop_depth(&self) -> usize {
        self.labels
            .iter()
            .filter(|l| l.continue_label.is_some())
            .count()
    }

    /// Whether `place` is the initialising assignment of a `let a;` local.
    fn initialises(&self, place: &Expr) -> bool {
        let ExprKind::Local(id) = &place.kind else {
            return false;
        };
        let depth = self.loop_depth();
        self.deferred.iter().any(|&(l, d)| l == *id && d == depth)
    }

    pub(super) fn immutable_reason(&self, e: &Expr) -> Option<String> {
        match &e.kind {
            ExprKind::Local(id) => {
                let l = &self.locals[id.0 as usize];
                // A registered described model handle mutates through its handle methods.
                if matches!(self.vars.shallow(&l.ty), Ty::Model(m) if !m.prepared) {
                    return None;
                }
                (!l.mutable).then(|| {
                    format!(
                        "cannot assign to or borrow `{}` mutably: it is not declared `mut`",
                        l.name
                    )
                })
            }
            ExprKind::Field(base, _) | ExprKind::Index(base, _) => self.immutable_reason(base),
            ExprKind::Deref(inner) => match self.vars.shallow(&inner.ty) {
                Ty::Ref(true, _) => None,
                // A model changes through its handle's methods.
                Ty::Ref(false, m)
                    if self.cx.is_model_ty(&self.vars.shallow(&m))
                        || matches!(self.vars.shallow(&m), Ty::Model(m) if !m.prepared) =>
                {
                    None
                }
                Ty::Ref(false, _) => Some("cannot assign through a `&` reference".into()),
                _ => None,
            },
            ExprKind::Static(_) | ExprKind::Const(_) => {
                Some("constants and statics are immutable".into())
            }
            ExprKind::Error => None,
            _ => None,
        }
    }

    fn reference(&mut self, r: &syn::ExprReference, expected: Option<&Ty>) -> Expr {
        let span = self.span(r);
        let mutable = r.mutability.is_some();
        // `&a[lo..hi]`.
        if let syn::Expr::Index(ix) = r.expr.as_ref()
            && let syn::Expr::Range(range) = ix.index.as_ref()
        {
            return self.sub_slice(&ix.expr, range, mutable, span);
        }
        // `&a[i]`, or `&a[range]` with a range value.
        if let syn::Expr::Index(ix) = r.expr.as_ref() {
            let base = self.expr(&ix.expr, None);
            let base = self.place_auto_deref(base);
            let idx = self.index_value(&ix.index);
            if let Ty::Range(_, inclusive) = self.shallow(&idx.ty) {
                let a = self.fresh_ident("range");
                self.scopes.push(Vec::new());
                let (bind, _) = self.temp_stmt(&a, idx, false);
                let lo = self.expr_coerce(&syn::parse_quote!(#a.__lo), &Ty::usize());
                let hi = self.expr_coerce(&syn::parse_quote!(#a.__hi), &Ty::usize());
                self.scopes.pop();
                let slice = self.slice_of(base, Some(lo), Some(hi), inclusive, mutable, span);
                let ty = slice.ty.clone();
                return mk(
                    ExprKind::Block(Block {
                        stmts: vec![bind],
                        tail: Some(Box::new(slice)),
                    }),
                    ty,
                    span,
                );
            }
            let idx = self.coerce(idx, &Ty::usize());
            let e = self.index_of(base, idx, self.span(ix));
            if mutable {
                self.check_mutable_place(&e);
            }
            let ty = Ty::Ref(mutable, Box::new(e.ty.clone()));
            return mk(ExprKind::Ref(mutable, Box::new(e)), ty, span);
        }
        let inner_exp = expected.map(|t| self.shallow(t)).and_then(|t| match t {
            Ty::Ref(_, i) => Some(*i),
            _ => None,
        });
        let e = self.expr(&r.expr, inner_exp.as_ref());
        if mutable {
            self.check_mutable_place(&e);
        }
        // `&[..]` of constants is `'static` data, as a slice constant.
        if !mutable
            && !self.in_const
            && matches!(r.expr.as_ref(), syn::Expr::Array(_) | syn::Expr::Repeat(_))
            && self.settled(&e.ty)
        {
            let mut unresolved = false;
            let ty = self.vars.resolve(&e.ty, &mut unresolved);
            if !unresolved
                && let Some((id, ty)) = self.cx.promote_borrow(
                    self.module,
                    self.self_ty.as_ref(),
                    &r.expr,
                    self.file,
                    &ty,
                )
            {
                return mk(ExprKind::Const(id), ty, span);
            }
        }
        let ty = Ty::Ref(mutable, Box::new(e.ty.clone()));
        mk(ExprKind::Ref(mutable, Box::new(e)), ty, span)
    }

    /// Whether `ty` has no inference variable left, numeric literals'
    /// included, so that nothing later can change it.
    fn settled(&self, ty: &Ty) -> bool {
        match self.shallow(ty) {
            Ty::Infer(_) | Ty::Error | Ty::ArrayParam(..) | Ty::Param(_) | Ty::Opaque(_) => false,
            Ty::FnPtr(ps, r) => ps.iter().all(|t| self.settled(t)) && self.settled(&r),
            Ty::Tuple(ts) | Ty::Generic(_, ts) => ts.iter().all(|t| self.settled(t)),
            Ty::Model(m) => m.args.iter().all(|t| self.settled(t)),
            Ty::Array(t, _)
            | Ty::Slice(t)
            | Ty::Vec(t)
            | Ty::Cow(t)
            | Ty::Signal(t)
            | Ty::Option(t)
            | Ty::Ref(_, t)
            | Ty::Range(t, _) => self.settled(&t),
            Ty::Result(a, b) => self.settled(&a) && self.settled(&b),
            _ => true,
        }
    }

    pub(crate) fn sub_slice(
        &mut self,
        base: &syn::Expr,
        range: &syn::ExprRange,
        mutable: bool,
        span: Span,
    ) -> Expr {
        let b = self.expr(base, None);
        let b = self.place_auto_deref(b);
        let start = range
            .start
            .as_ref()
            .map(|s| self.expr_coerce(s, &Ty::usize()));
        let end = range
            .end
            .as_ref()
            .map(|s| self.expr_coerce(s, &Ty::usize()));
        let inclusive = matches!(range.limits, syn::RangeLimits::Closed(_));
        self.slice_of(b, start, end, inclusive, mutable, span)
    }

    /// The borrowed sub-slice of `b` (no reference) between `start` and
    /// `end`.
    fn slice_of(
        &mut self,
        b: Expr,
        start: Option<Expr>,
        end: Option<Expr>,
        inclusive: bool,
        mutable: bool,
        span: Span,
    ) -> Expr {
        let bt = self.shallow(&b.ty);
        let elem_ty = match &bt {
            Ty::Array(t, _) | Ty::Slice(t) | Ty::Vec(t) => Ty::Slice(t.clone()),
            Ty::Cow(t) => {
                if mutable {
                    self.error(
                        codes::BAD_OPERANDS,
                        span,
                        "cannot mutably slice `Cow<'static, [T]>` directly",
                    );
                    return err_expr(span);
                }
                let r = self.autoref(b, false);
                let s = self.cow_as_slice(r, (**t).clone(), span);
                let derefed = mk(ExprKind::Deref(Box::new(s)), Ty::Slice(t.clone()), span);
                return mk(
                    ExprKind::SubSlice {
                        base: Box::new(derefed),
                        start: start.map(Box::new),
                        end: end.map(Box::new),
                        inclusive,
                    },
                    Ty::Ref(false, Box::new(Ty::Slice(t.clone()))),
                    span,
                );
            }
            Ty::Str | Ty::String => Ty::Str,
            Ty::Error => return err_expr(span),
            other => {
                let shown = self.show(other);
                self.error(codes::BAD_OPERANDS, span, format!("cannot slice `{shown}`"));
                return err_expr(span);
            }
        };
        if mutable {
            self.check_mutable_place(&b);
        }
        mk(
            ExprKind::SubSlice {
                base: Box::new(b),
                start: start.map(Box::new),
                end: end.map(Box::new),
                inclusive,
            },
            Ty::Ref(mutable, Box::new(elem_ty)),
            span,
        )
    }

    /// Insert derefs so `e` is not a reference.
    pub fn place_auto_deref(&mut self, mut e: Expr) -> Expr {
        loop {
            match self.shallow(&e.ty) {
                Ty::Ref(_, inner) => {
                    let span = e.span;
                    e = mk(ExprKind::Deref(Box::new(e)), *inner, span);
                }
                _ => return e,
            }
        }
    }

    fn field(&mut self, f: &syn::ExprField) -> Expr {
        let span = self.span(f);
        let base = self.expr(&f.base, None);
        let base = self.place_auto_deref(base);
        let bt = self.shallow(&base.ty);
        let (name, index) = match &f.member {
            syn::Member::Named(n) => (n.unraw().to_string(), None),
            syn::Member::Unnamed(i) => (i.index.to_string(), Some(i.index)),
        };
        // A row a native call lends (`ctx.style()`) holds its entity in a
        // local the block binds first.
        let (lent, base) = lent_row_parts(base);
        // A row of a described component reads and writes its fields in
        // place, whatever form its value crosses in.
        if let Some(comp) = native_row(&base) {
            return match comp.desc.fields.iter().position(|fd| fd.name == name) {
                Some(i) => {
                    let ty = self.cx.ty_from_ref(&comp.desc.fields[i].ty, span);
                    let field = mk(ExprKind::Field(Box::new(base), i as u32), ty, span);
                    match lent {
                        Some(stmts) => mk(
                            ExprKind::Block(Block {
                                stmts,
                                tail: Some(Box::new(field.clone())),
                            }),
                            field.ty,
                            span,
                        ),
                        None => field,
                    }
                }
                None => {
                    self.error(
                        codes::NO_FIELD,
                        span,
                        format!(
                            "component `{}` has no field `{name}` typed code reaches",
                            comp.desc.name
                        ),
                    );
                    err_expr(span)
                }
            };
        }
        match &bt {
            Ty::Error => err_expr(span),
            // `Range` has public `start` / `end`; the hidden names serve
            // expansions over both range kinds.
            Ty::Range(t, inclusive) => {
                let n = name.as_str();
                let i = if n == "__lo" || n == "start" && !inclusive {
                    0
                } else if n == "__hi" || n == "end" && !inclusive {
                    1
                } else {
                    let shown = self.show(&bt);
                    self.error(
                        codes::NO_FIELD,
                        span,
                        format!("no field `{name}` on type `{shown}`"),
                    );
                    return err_expr(span);
                };
                mk(ExprKind::Field(Box::new(base), i), (**t).clone(), span)
            }
            Ty::Tuple(ts) => match index {
                Some(i) if (i as usize) < ts.len() => {
                    let ty = ts[i as usize].clone();
                    mk(ExprKind::Field(Box::new(base), i), ty, span)
                }
                _ => {
                    self.error(codes::NO_FIELD, span, format!("no field `{name}` on tuple"));
                    err_expr(span)
                }
            },
            Ty::Adt(_) | Ty::Generic(..) => {
                let adt = self.cx.adt_of(&bt);
                let Some(adt) = adt else {
                    return err_expr(span);
                };
                if adt.kind == AdtKind::Enum {
                    self.error(
                        codes::NO_FIELD,
                        span,
                        format!("no field `{name}` on enum `{}`", adt.name),
                    );
                    return err_expr(span);
                }
                match adt.variants[0].fields.iter().position(|fd| fd.name == name) {
                    Some(i) => {
                        let ty = adt.variants[0].fields[i].ty.clone();
                        mk(ExprKind::Field(Box::new(base), i as u32), ty, span)
                    }
                    None => {
                        self.error(
                            codes::NO_FIELD,
                            span,
                            format!("no field `{name}` on type `{}`", adt.name),
                        );
                        err_expr(span)
                    }
                }
            }
            Ty::Extern(x) => {
                if let mirui_schema::api::TypeKind::Struct { fields, .. } = x.desc.kind
                    && let Some(i) = fields.iter().position(|fd| fd.name == name)
                {
                    let ty = self.cx.ty_from_ref(&fields[i].ty, span);
                    return mk(ExprKind::Field(Box::new(base), i as u32), ty, span);
                }
                // A packed value or an opaque handle reads a field through
                // its getter.
                let getter = match x.desc.kind {
                    mirui_schema::api::TypeKind::Packed { fields, .. }
                        if fields.iter().any(|fd| fd.name == name) =>
                    {
                        self.cx.extern_method(x, &name)
                    }
                    mirui_schema::api::TypeKind::Opaque { .. } => self.handle_field(x, &name),
                    _ => None,
                };
                if let Some(entry) = getter {
                    return self.native_call(
                        entry.namespace,
                        entry.id.unwrap_or(0),
                        entry.item,
                        Some(base),
                        &[],
                        span,
                    );
                }
                let mut d = Diagnostic::error(
                    codes::NO_FIELD,
                    span,
                    format!("no field `{name}` on type `{}`", x.desc.name),
                );
                if let Some(comp) = self.cx.catalog.find_component(x.namespace, x.desc.name)
                    && comp.item.fields.iter().any(|fd| fd.name == name)
                {
                    d = d.help(format!(
                        "the fields of a component are read on its row: a query row, or \
                         `ctx.style()` and a name bound to it (`ctx.style().{name}`); a \
                         `&{ty}` parameter may hold a `{ty}` value, which has no fields to read",
                        ty = x.desc.name
                    ));
                }
                self.push_diag(d);
                err_expr(span)
            }
            other => {
                let shown = self.show(other);
                self.error(
                    codes::NO_FIELD,
                    span,
                    format!("no field `{name}` on type `{shown}`"),
                );
                err_expr(span)
            }
        }
    }

    fn index(&mut self, i: &syn::ExprIndex) -> Expr {
        let span = self.span(i);
        if let syn::Expr::Range(_) = i.index.as_ref() {
            self.error(
                codes::UNSUPPORTED_EXPR,
                span,
                "a range index must be borrowed: write `&a[lo..hi]`",
            );
            return err_expr(span);
        }
        let base = self.expr(&i.expr, None);
        let base = self.place_auto_deref(base);
        let idx = self.index_value(&i.index);
        if let Ty::Range(..) = self.shallow(&idx.ty) {
            self.error(
                codes::UNSUPPORTED_EXPR,
                span,
                "a range index must be borrowed: write `&a[range]`",
            );
            return err_expr(span);
        }
        let idx = self.coerce(idx, &Ty::usize());
        self.index_of(base, idx, span)
    }

    /// An index: a `usize`, or a value that may be a range.
    fn index_value(&mut self, index: &syn::Expr) -> Expr {
        let maybe_range = matches!(
            peel_paren(index),
            syn::Expr::Path(_) | syn::Expr::Field(_) | syn::Expr::MethodCall(_)
        );
        let expected = (!maybe_range).then(Ty::usize);
        self.expr(index, expected.as_ref())
    }

    /// The element of `base` (no reference) at `idx`.
    fn index_of(&mut self, base: Expr, idx: Expr, span: Span) -> Expr {
        let bt = self.shallow(&base.ty);
        let elem = match &bt {
            Ty::Array(t, len) => {
                let const_index = match &idx.kind {
                    ExprKind::Lit(Lit::Int(n)) => Some(*n),
                    ExprKind::Const(def) => self.cx.consts.get(def).and_then(|state| match state {
                        super::ConstState::Done(Some((_, ConstValue::Int(n)))) => Some(*n),
                        _ => None,
                    }),
                    _ => None,
                };
                if let Some(n) = const_index
                    && (n < 0 || n >= i128::from(*len))
                {
                    self.cx.diags.push(
                        Diagnostic::error(
                            codes::LITERAL_OUT_OF_RANGE,
                            span,
                            format!(
                                "index out of bounds: the length is {len} but the index is {n}"
                            ),
                        )
                        .help(format!("use an index in `0..{len}`")),
                    );
                    return err_expr(span);
                }
                (**t).clone()
            }
            Ty::Slice(t) | Ty::Vec(t) => (**t).clone(),
            Ty::Cow(t) => {
                let elem = (**t).clone();
                let r = self.autoref(base, false);
                let s = self.cow_as_slice(r, elem.clone(), span);
                let derefed = mk(
                    ExprKind::Deref(Box::new(s)),
                    Ty::Slice(Box::new(elem.clone())),
                    span,
                );
                return mk(
                    ExprKind::Index(Box::new(derefed), Box::new(idx)),
                    elem,
                    span,
                );
            }
            Ty::Error => return err_expr(span),
            other => {
                let shown = self.show(other);
                self.error(
                    codes::BAD_OPERANDS,
                    span,
                    format!("cannot index into a value of type `{shown}`"),
                );
                return err_expr(span);
            }
        };
        mk(ExprKind::Index(Box::new(base), Box::new(idx)), elem, span)
    }

    fn cast(&mut self, c: &syn::ExprCast) -> Expr {
        let span = self.span(c);
        let to = self.lower_ty(&c.ty);
        let e = self.expr(&c.expr, None);
        let from = self.shallow(&e.ty);
        let to_s = self.shallow(&to);
        if from.is_error() || to_s.is_error() {
            return err_expr(span);
        }
        // Integer literal cast keeps its default type unless already fixed.
        let ok = match (&from, &to_s) {
            (f, t) if self.vars.is_numeric(f) && self.vars.is_numeric(t) => true,
            (Ty::Bool | Ty::Char, Ty::Int(_)) => true,
            (Ty::Int(IntTy::U8), Ty::Char) => true,
            (f, Ty::Char) if self.vars.is_int_var(f) => self.vars.unify(f, &Ty::Int(IntTy::U8)),
            (Ty::Adt(id), Ty::Int(_)) => {
                return self.enum_cast(e, *id, to_s.clone(), span);
            }
            (Ty::Ref(..), Ty::Ref(..)) => self.vars.unify(&from, &to_s),
            (a, b) if a == b => true,
            _ => false,
        };
        if !ok {
            let (f, t) = (self.show(&from), self.show(&to_s));
            self.error(
                codes::INVALID_CAST,
                span,
                format!("cannot cast `{f}` as `{t}`"),
            );
            return err_expr(span);
        }
        mk(ExprKind::Cast(Box::new(e)), to, span)
    }

    fn enum_cast(&mut self, e: Expr, id: DefId, to: Ty, span: Span) -> Expr {
        let Some(adt) = self.cx.adt(id).cloned() else {
            return err_expr(span);
        };
        if adt.kind != AdtKind::Enum || adt.variants.iter().any(|v| !v.fields.is_empty()) {
            self.error(
                codes::INVALID_CAST,
                span,
                format!(
                    "only enums without fields can be cast to integers (`{}`)",
                    adt.name
                ),
            );
            return err_expr(span);
        }
        let identity = adt
            .variants
            .iter()
            .enumerate()
            .all(|(i, v)| v.discriminant == i as i128);
        if identity {
            let idx = mk(
                ExprKind::VariantIndex(Box::new(e)),
                Ty::Int(IntTy::U32),
                span,
            );
            return mk(ExprKind::Cast(Box::new(idx)), to, span);
        }
        // Map each variant to its discriminant, wrapped to the target width.
        let arms = adt
            .variants
            .iter()
            .enumerate()
            .map(|(i, v)| Arm {
                pat: Pat {
                    kind: PatKind::Adt {
                        variant: i as u32,
                        fields: Vec::new(),
                    },
                    ty: Ty::Adt(id),
                    span,
                },
                guard: None,
                body: mk(
                    ExprKind::Lit(Lit::Int(wrap_to(v.discriminant, &to))),
                    to.clone(),
                    span,
                ),
            })
            .collect();
        mk(
            ExprKind::Match {
                scrutinee: Box::new(e),
                arms,
            },
            to,
            span,
        )
    }

    // ------------------------------------------------------------ control flow

    fn if_expr(&mut self, i: &syn::ExprIf, expected: Option<&Ty>) -> Expr {
        let span = self.span(i);
        if let syn::Expr::Let(l) = i.cond.as_ref() {
            // `if let P = e { a } else { b }` → `match e { P => a, _ => b }`.
            return self.if_let(
                l,
                &i.then_branch,
                i.else_branch.as_ref().map(|(_, e)| e.as_ref()),
                expected,
                span,
            );
        }
        if let Some(conds) = let_chain(&i.cond) {
            // `if a && let P = e && b { x } else { y }`: the conditions
            // nested, the value of `x` taken out when they all hold.
            let then = &i.then_branch;
            let sp = i.if_token.span;
            let Some((_, otherwise)) = &i.else_branch else {
                let nested = nest_conditions(&conds, quote::quote_spanned!(sp=> #then));
                return self.expr(&syn::parse_quote_spanned!(sp=> { #nested }), expected);
            };
            let taken = self.fresh_ident("chain");
            let value = self.fresh_ident("value");
            let nested = nest_conditions(
                &conds,
                quote::quote_spanned!(sp=> { #taken = Some(#then); }),
            );
            let desugared: syn::Expr = syn::parse_quote_spanned!(sp=> {
                let mut #taken = None;
                #nested
                match #taken {
                    Some(#value) => #value,
                    None => #otherwise,
                }
            });
            return self.expr(&desugared, expected);
        }
        if contains_let(&i.cond) {
            self.error(
                codes::LET_CHAIN,
                self.span(&i.cond),
                "`let` chains are not supported in dynamic modules",
            );
            return err_expr(span);
        }
        let cond = self.expr_coerce(&i.cond, &Ty::Bool);
        match &i.else_branch {
            None => {
                let then = self.block(&i.then_branch, Some(&Ty::Unit));
                let then = self.coerce(then, &Ty::Unit);
                mk(
                    ExprKind::If {
                        cond: Box::new(cond),
                        then: Box::new(then),
                        otherwise: None,
                    },
                    Ty::Unit,
                    span,
                )
            }
            Some((_, els)) => {
                let then = self.block(&i.then_branch, expected);
                let other = self.expr(els, expected.or(Some(&then.ty.clone())));
                let ty = match expected {
                    Some(t) if !matches!(self.shallow(t), Ty::Infer(_)) => {
                        let then2 = self.coerce(then, t);
                        let other2 = self.coerce(other, t);
                        let ty = self.join(&then2.ty, &other2.ty, span);
                        return mk(
                            ExprKind::If {
                                cond: Box::new(cond),
                                then: Box::new(then2),
                                otherwise: Some(Box::new(other2)),
                            },
                            ty,
                            span,
                        );
                    }
                    _ => self.join(&then.ty, &other.ty, other.span),
                };
                mk(
                    ExprKind::If {
                        cond: Box::new(cond),
                        then: Box::new(then),
                        otherwise: Some(Box::new(other)),
                    },
                    ty,
                    span,
                )
            }
        }
    }

    fn if_let(
        &mut self,
        l: &syn::ExprLet,
        then: &syn::Block,
        els: Option<&syn::Expr>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        if let Some(e) = self.if_query_get(l, then, els, expected, span) {
            return e;
        }
        let scrut = self.expr(&l.expr, None);
        let st = scrut.ty.clone();
        self.scopes.push(Vec::new());
        let pat = self.pat(&l.pat, &st);
        let then_e = self.block(
            then,
            if els.is_some() {
                expected
            } else {
                Some(&Ty::Unit)
            },
        );
        self.scopes.pop();
        let (other, ty) = match els {
            Some(e) => {
                let o = self.expr(e, expected.or(Some(&then_e.ty.clone())));
                let ty = self.join(&then_e.ty, &o.ty, o.span);
                (o, ty)
            }
            None => {
                let then_ty = then_e.ty.clone();
                if !matches!(self.shallow(&then_ty), Ty::Never)
                    && !self.vars.unify(&then_ty, &Ty::Unit)
                {
                    self.mismatch(then_e.span, &Ty::Unit, &then_ty);
                }
                (unit(span), Ty::Unit)
            }
        };
        let wild = Pat {
            kind: PatKind::Wild,
            ty: st,
            span,
        };
        mk(
            ExprKind::Match {
                scrutinee: Box::new(scrut),
                arms: vec![
                    Arm {
                        pat,
                        guard: None,
                        body: then_e,
                    },
                    Arm {
                        pat: wild,
                        guard: None,
                        body: other,
                    },
                ],
            },
            ty,
            span,
        )
    }

    fn match_expr(&mut self, m: &syn::ExprMatch, expected: Option<&Ty>) -> Expr {
        let span = self.span(m);
        let scrut = self.expr(&m.expr, None);
        let st = scrut.ty.clone();
        let result_ty = match expected {
            Some(t) => t.clone(),
            None => self.vars.general(),
        };
        let mut arms = Vec::new();
        let mut all_never = true;
        for arm in &m.arms {
            self.scopes.push(Vec::new());
            let pat = self.pat(&arm.pat, &st);
            let guard = arm
                .guard
                .as_ref()
                .map(|(_, g)| self.expr_coerce(g, &Ty::Bool));
            let body = self.expr(&arm.body, Some(&result_ty));
            let body = self.coerce(body, &result_ty);
            if !matches!(self.shallow(&body.ty), Ty::Never) {
                all_never = false;
            }
            self.scopes.pop();
            arms.push(Arm { pat, guard, body });
        }
        let ty = if all_never && !m.arms.is_empty() {
            // Leave `result_ty` unconstrained only if nothing else bound it.
            if matches!(self.shallow(&result_ty), Ty::Infer(_)) {
                Ty::Never
            } else {
                result_ty
            }
        } else if m.arms.is_empty() {
            Ty::Never
        } else {
            result_ty
        };
        mk(
            ExprKind::Match {
                scrutinee: Box::new(scrut),
                arms,
            },
            ty,
            span,
        )
    }

    fn find_label(&mut self, name: Option<&str>, span: Span, want_loop: bool) -> Option<usize> {
        let found = self.labels.iter().rposition(|l| match name {
            Some(n) => l.name.as_deref() == Some(n),
            None => l.continue_label.is_some(),
        });
        match found {
            Some(i) if want_loop && self.labels[i].continue_label.is_none() => {
                self.error(
                    codes::BREAK_OUTSIDE_LOOP,
                    span,
                    "`continue` must target a loop",
                );
                None
            }
            Some(i) => Some(i),
            None => {
                let msg = match name {
                    Some(n) => format!("use of undeclared label `'{n}`"),
                    None => "`break` or `continue` outside of a loop".to_string(),
                };
                self.error(codes::BREAK_OUTSIDE_LOOP, span, msg);
                None
            }
        }
    }

    fn break_expr(&mut self, b: &syn::ExprBreak) -> Expr {
        let span = self.span(b);
        let name = b.label.as_ref().map(|l| l.ident.unraw().to_string());
        let Some(i) = self.find_label(name.as_deref(), span, false) else {
            if let Some(v) = &b.expr {
                let _ = self.expr(v, None);
            }
            return err_expr(span);
        };
        self.labels[i].has_break = true;
        let target = self.labels[i].break_label;
        let value = match (&b.expr, self.labels[i].break_ty.clone()) {
            (Some(v), Some(t)) => Some(Box::new(self.expr_coerce(v, &t))),
            (Some(v), None) => {
                self.error(
                    codes::TYPE_MISMATCH,
                    self.span(v),
                    "`break` with a value is only allowed in `loop`",
                );
                None
            }
            (None, Some(t)) => {
                if !self.vars.unify(&t, &Ty::Unit) {
                    self.mismatch(span, &t, &Ty::Unit);
                }
                None
            }
            (None, None) => None,
        };
        let jump = mk(
            ExprKind::Break {
                label: target,
                value,
            },
            Ty::Never,
            span,
        );
        self.with_exit_cleanups(Some(i), jump)
    }

    /// `jump` (a `return`, or a `break` / `continue` to label `to`) with
    /// the exit cleanups of the scopes it leaves run first, innermost
    /// first, after its value is computed.
    fn with_exit_cleanups(&mut self, to: Option<usize>, jump: Expr) -> Expr {
        let leaving: Vec<syn::Expr> = self
            .exit_cleanups
            .iter()
            .rev()
            .filter(|(_, outside)| to.is_none_or(|i| i < *outside))
            .map(|(c, _)| c.clone())
            .collect();
        if leaving.is_empty() {
            return jump;
        }
        let span = jump.span;
        let mut stmts = Vec::new();
        let mut jump = jump;
        let value = match &mut jump.kind {
            ExprKind::Return(v) | ExprKind::Break { value: v, .. } => v.take(),
            _ => None,
        };
        if let Some(v) = value {
            let ty = v.ty.clone();
            let tmp = self.new_local("<jump value>", ty.clone(), false, span);
            stmts.push(Stmt::Let {
                pat: Pat {
                    kind: PatKind::Binding {
                        local: tmp,
                        by_ref: None,
                        sub: None,
                    },
                    ty: ty.clone(),
                    span,
                },
                init: Some(*v),
                otherwise: None,
            });
            if let ExprKind::Return(v) | ExprKind::Break { value: v, .. } = &mut jump.kind {
                *v = Some(Box::new(mk(ExprKind::Local(tmp), ty, span)));
            }
        }
        let saved = std::mem::take(&mut self.exit_cleanups);
        for c in &leaving {
            stmts.push(Stmt::Expr(self.expr(c, Some(&Ty::Unit))));
        }
        self.exit_cleanups = saved;
        mk(
            ExprKind::Block(Block {
                stmts,
                tail: Some(Box::new(jump)),
            }),
            Ty::Never,
            span,
        )
    }

    pub fn push_loop(&mut self, name: Option<String>, break_ty: Option<Ty>) -> LabelId {
        let id = self.new_label();
        self.labels.push(LabelScope {
            name,
            break_label: id,
            continue_label: Some(id),
            break_ty,
            has_break: false,
        });
        id
    }

    fn loop_expr(&mut self, l: &syn::ExprLoop, expected: Option<&Ty>) -> Expr {
        let span = self.span(l);
        let bt = expected.cloned().unwrap_or_else(|| self.vars.general());
        let name = l.label.as_ref().map(|x| x.name.ident.unraw().to_string());
        let id = self.push_loop(name, Some(bt.clone()));
        let body = self.block(&l.body, Some(&Ty::Unit));
        let body = self.coerce(body, &Ty::Unit);
        let scope = self.labels.pop().expect("label");
        let ty = if scope.has_break { bt } else { Ty::Never };
        mk(
            ExprKind::Loop {
                label: id,
                body: Box::new(body),
            },
            ty,
            span,
        )
    }

    fn labeled_block(
        &mut self,
        label: &syn::Label,
        block: &syn::Block,
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        let bt = expected.cloned().unwrap_or_else(|| self.vars.general());
        let id = self.new_label();
        self.labels.push(LabelScope {
            name: Some(label.name.ident.unraw().to_string()),
            break_label: id,
            continue_label: None,
            break_ty: Some(bt.clone()),
            has_break: false,
        });
        let body = self.block(block, Some(&bt));
        let body = self.coerce(body, &bt);
        self.labels.pop();
        // `'a: { body }` → `'a: loop { break 'a body }`.
        let ty = bt;
        let brk = mk(
            ExprKind::Break {
                label: id,
                value: Some(Box::new(body)),
            },
            Ty::Never,
            span,
        );
        mk(
            ExprKind::Loop {
                label: id,
                body: Box::new(brk),
            },
            ty,
            span,
        )
    }

    fn while_expr(&mut self, w: &syn::ExprWhile) -> Expr {
        let span = self.span(w);
        if let Some(conds) = let_chain(&w.cond) {
            // `while a && let P = e { body }`: a loop running the body
            // while the nested conditions hold.
            let sp = w.while_token.span;
            let body = &w.body;
            let label = &w.label;
            let nested = nest_conditions(&conds, quote::quote_spanned!(sp=> { #body continue; }));
            let desugared: syn::Expr = syn::parse_quote_spanned!(sp=> #label loop {
                #nested
                break;
            });
            return self.expr(&desugared, Some(&Ty::Unit));
        }
        let name = w.label.as_ref().map(|x| x.name.ident.unraw().to_string());
        let id = self.push_loop(name, None);
        let body = if let syn::Expr::Let(l) = w.cond.as_ref() {
            // `while let P = e { body }` → `loop { match e { P => body, _ => break } }`.
            let scrut = self.expr(&l.expr, None);
            let st = scrut.ty.clone();
            self.scopes.push(Vec::new());
            let pat = self.pat(&l.pat, &st);
            let b = self.block(&w.body, Some(&Ty::Unit));
            let b = self.coerce(b, &Ty::Unit);
            self.scopes.pop();
            mk(
                ExprKind::Match {
                    scrutinee: Box::new(scrut),
                    arms: vec![
                        Arm {
                            pat,
                            guard: None,
                            body: b,
                        },
                        Arm {
                            pat: Pat {
                                kind: PatKind::Wild,
                                ty: st,
                                span,
                            },
                            guard: None,
                            body: mk(
                                ExprKind::Break {
                                    label: id,
                                    value: None,
                                },
                                Ty::Never,
                                span,
                            ),
                        },
                    ],
                },
                Ty::Unit,
                span,
            )
        } else {
            if contains_let(&w.cond) {
                self.error(
                    codes::LET_CHAIN,
                    self.span(&w.cond),
                    "`let` chains are not supported in dynamic modules",
                );
            }
            let cond = self.expr_coerce(&w.cond, &Ty::Bool);
            let b = self.block(&w.body, Some(&Ty::Unit));
            let b = self.coerce(b, &Ty::Unit);
            let not = mk(ExprKind::Unary(UnOp::Not, Box::new(cond)), Ty::Bool, span);
            let brk = mk(
                ExprKind::Break {
                    label: id,
                    value: None,
                },
                Ty::Never,
                span,
            );
            mk(
                ExprKind::Block(Block {
                    stmts: vec![Stmt::Expr(mk(
                        ExprKind::If {
                            cond: Box::new(not),
                            then: Box::new(brk),
                            otherwise: None,
                        },
                        Ty::Unit,
                        span,
                    ))],
                    tail: Some(Box::new(b)),
                }),
                Ty::Unit,
                span,
            )
        };
        self.labels.pop();
        mk(
            ExprKind::Loop {
                label: id,
                body: Box::new(body),
            },
            Ty::Unit,
            span,
        )
    }

    fn try_expr(&mut self, t: &syn::ExprTry) -> Expr {
        let span = self.span(t);
        let v = self.expr(&t.expr, None);
        let vt = self.shallow(&v.ty);
        let rt = self.shallow(&self.ret_ty.clone());
        let tmp = self.fresh_ident("try");
        self.scopes.push(Vec::new());
        let (stmt, _) = self.temp_stmt(&tmp, v, false);
        let sp = proc_macro2::Span::call_site();
        let body: syn::Expr = match (&vt, &rt) {
            (Ty::Option(_), Ty::Option(_)) => {
                syn::parse_quote_spanned!(sp=> match #tmp { Some(v) => v, None => return None })
            }
            (Ty::Result(..), Ty::Result(..)) => {
                syn::parse_quote_spanned!(sp=> match #tmp { Ok(v) => v, Err(e) => return Err(e) })
            }
            (Ty::Error, _) | (_, Ty::Error) => {
                self.scopes.pop();
                return err_expr(span);
            }
            _ => {
                let (a, b) = (self.show(&vt), self.show(&rt));
                self.error(
                    codes::QUESTION_MARK_CONTEXT,
                    span,
                    format!("`?` on `{a}` in a function returning `{b}`"),
                );
                self.scopes.pop();
                return err_expr(span);
            }
        };
        let e = self.expr(&body, None);
        self.scopes.pop();
        let ty = e.ty.clone();
        mk(
            ExprKind::Block(Block {
                stmts: vec![stmt],
                tail: Some(Box::new(e)),
            }),
            ty,
            span,
        )
    }

    fn range_expr(&mut self, r: &syn::ExprRange, expected: Option<&Ty>) -> Expr {
        let span = self.span(r);
        let inclusive = matches!(r.limits, syn::RangeLimits::Closed(_));
        let elem_exp = expected.map(|t| self.shallow(t)).and_then(|t| match t {
            Ty::Range(e, _) => Some(*e),
            _ => None,
        });
        let elem = elem_exp.unwrap_or_else(|| self.vars.general());
        let (Some(start), Some(end)) = (&r.start, &r.end) else {
            self.error(
                codes::UNSUPPORTED_EXPR,
                span,
                "open ranges are only supported in slicing (`&a[lo..]`)",
            );
            return err_expr(span);
        };
        let s = self.expr_coerce(start, &elem);
        let e = self.expr_coerce(end, &elem);
        let ty = Ty::Range(Box::new(elem), inclusive);
        mk(ExprKind::Tuple(vec![s, e]), ty, span)
    }

    // ------------------------------------------------------------ paths

    fn path_expr(&mut self, p: &syn::ExprPath, expected: Option<&Ty>) -> Expr {
        let span = self.span(p);
        if p.qself.is_some() {
            return match self.qualified_target(p, span) {
                Some(target) => self.value_of(target, &p.path, expected, span),
                None => err_expr(span),
            };
        }
        let segs: Vec<String> = p
            .path
            .segments
            .iter()
            .map(|s| s.ident.unraw().to_string())
            .collect();
        if segs.len() == 1 {
            if let Some(id) = self.lookup_local(&segs[0]) {
                if let Some(row) = self.row_expr(id, span) {
                    return row;
                }
                let ty = self.locals[id.0 as usize].ty.clone();
                self.note_iterator_local(id, span);
                return mk(ExprKind::Local(id), ty, span);
            }
            if let Some(e) = self.const_param_expr(&segs[0], span) {
                return e;
            }
        }
        match self.resolve_value_path(&p.path, span) {
            Some(target) => self.value_of(target, &p.path, expected, span),
            None => err_expr(span),
        }
    }

    /// Resolve a value path to its target.
    pub fn resolve_value_path(&mut self, path: &syn::Path, span: Span) -> Option<ValueTarget> {
        let segs: Vec<String> = path
            .segments
            .iter()
            .map(|s| s.ident.unraw().to_string())
            .collect();
        // `Self::X` / `Self { .. }` / `Self(..)`.
        if segs[0] == "Self" {
            let Some(st) = self.self_ty.clone() else {
                self.error(
                    codes::UNRESOLVED_NAME,
                    span,
                    "`Self` is only available in impls",
                );
                return None;
            };
            if segs.len() == 1 {
                return Some(ValueTarget::SelfCtor(st));
            }
            return self.assoc_target(st, &segs[1], path, span);
        }
        // `T::item` on a generic parameter of the function being lowered.
        if segs.len() == 2
            && let Some(t) = self.cx.generic_param(&segs[0])
        {
            return self.assoc_target(t, &segs[1], path, span);
        }
        let Some(pr) = self.cx.res.resolve_segments(self.module, &segs, Ns::Value) else {
            // A described native unit struct (`Frozen`) is its own value.
            if let Some(pr) = self.cx.res.resolve_segments(self.module, &segs, Ns::Type)
                && pr.consumed == segs.len()
                && let Res::Extern(ExternRes::Type(ns, desc)) = pr.res
                && matches!(
                    desc.kind,
                    mirui_schema::api::TypeKind::Struct { fields: [], .. }
                )
            {
                return Some(ValueTarget::SelfCtor(self.cx.extern_ty(ns, desc)));
            }
            self.cx
                .res
                .report_unresolved(&mut self.cx.diags, span, &segs.join("::"), Ns::Value);
            return None;
        };
        if pr.res == Res::Err {
            return None;
        }
        if pr.consumed == segs.len() {
            return Some(match pr.res {
                Res::Extern(ExternRes::Variant(ns, desc, idx)) => {
                    ValueTarget::ExternVariant(self.cx.extern_ty(ns, desc), idx as u32)
                }
                Res::Extern(ExternRes::Type(ns, desc)) => {
                    ValueTarget::SelfCtor(self.cx.extern_ty(ns, desc))
                }
                other => ValueTarget::Res(other),
            });
        }
        // Remaining segment(s) name an associated item of a type.
        if pr.consumed + 1 != segs.len() {
            self.cx
                .res
                .report_unresolved(&mut self.cx.diags, span, &segs.join("::"), Ns::Value);
            return None;
        }
        let owner_seg = &path.segments[pr.consumed - 1];
        let owner_ty = match pr.res {
            Res::Def(id) => match self.cx.def(id).kind {
                DefKind::Struct | DefKind::Enum => {
                    let (module, file, st) = (self.module, self.file, self.self_ty.clone());
                    if self.cx.is_generic_adt(id) {
                        self.cx.generic_adt_ty(
                            id,
                            owner_seg,
                            module,
                            st.as_ref(),
                            file,
                            Some(&mut self.vars),
                            span,
                        )
                    } else {
                        Ty::Adt(id)
                    }
                }
                DefKind::TypeAlias => {
                    let ItemNode::TypeAlias(t) = &self.cx.def(id).node else {
                        return None;
                    };
                    let d = self.cx.def(id);
                    self.cx.lower_ty(d.module, None, t, d.file, None)
                }
                DefKind::Trait => {
                    return Some(ValueTarget::TraitItem(id, segs[pr.consumed].clone()));
                }
                _ => {
                    self.cx.res.report_unresolved(
                        &mut self.cx.diags,
                        span,
                        &segs.join("::"),
                        Ns::Value,
                    );
                    return None;
                }
            },
            Res::Lang(l) => match l {
                Lang::Int(i) => Ty::Int(i),
                Lang::Float(f) => Ty::Float(f),
                Lang::Bool => Ty::Bool,
                Lang::Char => Ty::Char,
                Lang::Str => Ty::Str,
                Lang::String => Ty::String,
                Lang::Vec => {
                    let args = self.segment_generic_args(owner_seg);
                    let elem = args
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| self.vars.general());
                    Ty::Vec(Box::new(elem))
                }
                Lang::Cow => {
                    let args = self.segment_generic_args(owner_seg);
                    match args.into_iter().next() {
                        Some(Ty::Str) => Ty::String,
                        Some(Ty::Slice(elem)) => Ty::Cow(elem),
                        Some(other) => Ty::Cow(Box::new(other)),
                        None => Ty::Cow(Box::new(self.vars.general())),
                    }
                }
                Lang::ModelList => {
                    let args = self.segment_generic_args(owner_seg);
                    let elem = args
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| self.vars.general());
                    Ty::ModelList(Box::new(elem), false)
                }
                Lang::ModelMap => {
                    let mut args = self.segment_generic_args(owner_seg).into_iter();
                    let key = args.next().unwrap_or_else(|| self.vars.general());
                    let val = args.next().unwrap_or_else(|| self.vars.general());
                    if !self.cx.validate_collection_key_ty("ModelMap", &key, span) {
                        return None;
                    }
                    Ty::ModelMap(Box::new(key), Box::new(val), false)
                }
                Lang::ModelSet => {
                    let args = self.segment_generic_args(owner_seg);
                    let key = args
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| self.vars.general());
                    if !self.cx.validate_collection_key_ty("ModelSet", &key, span) {
                        return None;
                    }
                    Ty::ModelSet(Box::new(key), false)
                }
                Lang::Option => {
                    let args = self.segment_generic_args(owner_seg);
                    let elem = args
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| self.vars.general());
                    Ty::Option(Box::new(elem))
                }
                Lang::Indirection(n) => {
                    self.push_diag(super::indirection_error(n, span));
                    return None;
                }
                Lang::Collection(n) => {
                    self.error(
                        codes::UNKNOWN_TYPE,
                        span,
                        format!("`{n}` is not supported in dynamic modules"),
                    );
                    return None;
                }
                _ => {
                    self.cx.res.report_unresolved(
                        &mut self.cx.diags,
                        span,
                        &segs.join("::"),
                        Ns::Value,
                    );
                    return None;
                }
            },
            Res::Extern(ExternRes::Type(ns, desc)) => {
                if ns == "mirui" && desc.name == "Signal" {
                    let given = self.segment_generic_args(&path.segments[pr.consumed - 1]);
                    if let [arg] = given.as_slice() {
                        match self.cx.described_arg(ns, desc, arg, span) {
                            Some(r) => Ty::Extern(crate::thir::ty::ExternTy {
                                namespace: ns,
                                desc,
                                arg: Some(r),
                            }),
                            None => Ty::Signal(Box::new(arg.clone())),
                        }
                    } else {
                        self.cx.extern_ty(ns, desc)
                    }
                } else {
                    self.cx.extern_ty(ns, desc)
                }
            }
            Res::Extern(ExternRes::Model(namespace, desc)) => {
                let given = self.segment_generic_args(&path.segments[pr.consumed - 1]);
                let expected = desc.generics.len();
                let args = if expected == 0 {
                    if !given.is_empty() {
                        self.error(
                            codes::GENERICS,
                            span,
                            format!("`{}` takes 0 generic arguments", desc.name),
                        );
                    }
                    Vec::new()
                } else if given.is_empty() {
                    (0..expected).map(|_| self.vars.general()).collect()
                } else if given.len() == expected {
                    given
                } else {
                    self.error(
                        codes::GENERICS,
                        span,
                        format!(
                            "`{}` takes {expected} generic argument{}",
                            desc.name,
                            if expected == 1 { "" } else { "s" }
                        ),
                    );
                    vec![Ty::Error; expected]
                };
                Ty::Model(crate::thir::ModelTy {
                    namespace,
                    desc,
                    prepared: true,
                    args,
                })
            }
            _ => {
                self.cx.res.report_unresolved(
                    &mut self.cx.diags,
                    span,
                    &segs.join("::"),
                    Ns::Value,
                );
                return None;
            }
        };
        self.assoc_target(owner_ty, &segs[pr.consumed], path, span)
    }

    fn segment_generic_args(&mut self, seg: &syn::PathSegment) -> Vec<Ty> {
        match &seg.arguments {
            syn::PathArguments::AngleBracketed(a) => a
                .args
                .iter()
                .filter_map(|g| match g {
                    syn::GenericArgument::Type(t) => Some(self.lower_ty(t)),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// `Type::f(..)` on a native generic type the catalog describes at
    /// several type arguments (`Signal::new(v)`): the instantiation the
    /// expected type names, else the one whose first parameter takes the
    /// first argument, an unsuffixed literal taking its default type
    /// (`i32`, `f64`), as Rust infers it.
    fn instantiated_call(
        &mut self,
        x: &crate::thir::ty::ExternTy,
        candidates: Vec<(
            mirui_schema::api::CatalogEntry<mirui_schema::api::CallableRef>,
            &'static mirui_schema::api::TyRef,
        )>,
        args: &[&syn::Expr],
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        let call =
            |this: &mut Self,
             entry: &mirui_schema::api::CatalogEntry<mirui_schema::api::CallableRef>| {
                this.native_call(
                    entry.namespace,
                    entry.id.unwrap_or(0),
                    entry.item,
                    None,
                    args,
                    span,
                )
            };
        if let Some(Ty::Extern(e)) = expected.map(|t| self.shallow(t))
            && e.namespace == x.namespace
            && e.desc.name == x.desc.name
            && let Some((entry, _)) = candidates.iter().find(|(_, a)| Some(*a) == e.arg)
        {
            return call(self, entry);
        }
        if x.namespace == "mirui"
            && x.desc.name == "Signal"
            && let [first] = args
            && let Some(Ty::Signal(elem)) = expected.map(|t| self.shallow(t))
        {
            let value = self.expr_coerce(first, &elem);
            return mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic("Signal::new_any".into()),
                    args: vec![value],
                },
                Ty::Signal(elem),
                span,
            );
        }
        let first_param = |entry: &mirui_schema::api::CatalogEntry<
            mirui_schema::api::CallableRef,
        >| match entry.item {
            mirui_schema::api::CallableRef::Method { item, .. } => {
                item.params.first().map(|p| p.ty)
            }
            _ => None,
        };
        let Some(first) = args.first() else {
            return call(self, &candidates[0].0);
        };
        let value = self.expr(first, None);
        let t = self.shallow(&value.ty);
        let default = if self.vars.is_int_var(&t) {
            Some(Ty::Int(IntTy::I32))
        } else if self.vars.is_float_var(&t) {
            Some(Ty::Float(FloatTy::F64))
        } else {
            None
        };
        let mut chosen = None;
        for (entry, _) in &candidates {
            let Some(p) = first_param(entry) else {
                continue;
            };
            let pt = self.cx.ty_from_ref(&p, span);
            let fits = match &default {
                Some(d) => pt == *d,
                None => {
                    let snapshot = self.vars.clone();
                    let ok = self.vars.unify(&t, &pt);
                    self.vars = snapshot;
                    ok
                }
            };
            if fits {
                chosen = Some(*entry);
                break;
            }
        }
        if chosen.is_none() && (self.vars.is_int_var(&t) || self.vars.is_float_var(&t)) {
            let int = self.vars.is_int_var(&t);
            let matching: Vec<_> = candidates
                .iter()
                .filter(|(entry, _)| {
                    first_param(entry).is_some_and(|p| {
                        let pt = self.cx.ty_from_ref(&p, span);
                        if int {
                            pt.is_integer()
                        } else {
                            matches!(pt, Ty::Float(_))
                        }
                    })
                })
                .map(|(entry, _)| *entry)
                .collect();
            if let [one] = matching.as_slice() {
                chosen = Some(*one);
            }
        }
        if chosen.is_none() && x.namespace == "mirui" && x.desc.name == "Signal" && args.len() == 1
        {
            let elem = if let Some(d) = default {
                self.vars.unify(&t, &d);
                d
            } else {
                t
            };
            return mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic("Signal::new_any".into()),
                    args: vec![value],
                },
                Ty::Signal(Box::new(elem)),
                span,
            );
        }
        let entry = chosen.unwrap_or(candidates[0].0);
        self.pending_arg = Some(value);
        let e = call(self, &entry);
        self.pending_arg = None;
        e
    }

    pub(crate) fn assoc_target(
        &mut self,
        owner: Ty,
        name: &str,
        path: &syn::Path,
        span: Span,
    ) -> Option<ValueTarget> {
        let _ = path;
        match &owner {
            Ty::Adt(id) | Ty::Generic(id, _) if self.cx.def(*id).kind == DefKind::Enum => {
                if let Some(v) = self.cx.res.enum_variant(*id, name) {
                    return Some(ValueTarget::Res(Res::Def(v)));
                }
            }
            Ty::Extern(x) => {
                if let mirui_schema::api::TypeKind::Enum { variants } = x.desc.kind
                    && let Some(i) = variants.iter().position(|v| v.name == name)
                {
                    return Some(ValueTarget::ExternVariant(owner.clone(), i as u32));
                }
                if let Some(entry) = self.cx.catalog.find_const(x.namespace, x.desc.name, name) {
                    return Some(ValueTarget::ExternCall(
                        owner.clone(),
                        entry.namespace,
                        entry.id.unwrap_or(0),
                        entry.item,
                    ));
                }
                if let Some(entry) = self.cx.extern_method(x, name) {
                    return Some(ValueTarget::ExternCall(
                        owner.clone(),
                        entry.namespace,
                        entry.id.unwrap_or(0),
                        entry.item,
                    ));
                }
                if name == "new"
                    && let Some(entry) = self.cx.catalog.find_component(x.namespace, x.desc.name)
                    && let Some(id) = entry.id
                {
                    return Some(ValueTarget::ExternCall(
                        owner.clone(),
                        entry.namespace,
                        id,
                        mirui_schema::api::CallableRef::ComponentNew(entry.item),
                    ));
                }
                let mut d = Diagnostic::error(
                    codes::UNKNOWN_EXTERN,
                    span,
                    format!(
                        "no associated item `{name}` on `{}` in the API catalog",
                        x.desc.name
                    ),
                );
                if let Some(help) = crate::undescribed::help(x.namespace, x.desc.name, name) {
                    d = d.help(help);
                }
                self.push_diag(d);
                return None;
            }
            Ty::Model(m) => {
                let model = m.desc.name;
                let entry = self.cx.catalog.find_callable(m.namespace, &mut |c| {
                    matches!(c, mirui_schema::api::CallableRef::ModelNew { model: d, item }
                        if d.name == model && item.name == name)
                });
                if let Some(entry) = entry {
                    return Some(ValueTarget::ExternCall(
                        owner.clone(),
                        entry.namespace,
                        entry.id.unwrap_or(0),
                        entry.item,
                    ));
                }
                self.error(
                    codes::UNKNOWN_EXTERN,
                    span,
                    format!("`{model}` has no constructor `{name}` in the API catalog"),
                );
                return None;
            }
            _ => {}
        }
        if let Some(item) = self.cx.inherent_item(&owner, name) {
            return Some(ValueTarget::Assoc(owner, item));
        }
        if let Some((item, _)) = self.cx.trait_item(&owner, name) {
            return Some(ValueTarget::Assoc(owner, item));
        }
        // `Option::None` / `Option::Some` reached through the type's full
        // path (`core::option::Option::None`): its variants.
        if matches!(owner, Ty::Option(_)) {
            match name {
                "None" => return Some(ValueTarget::Res(Res::Lang(Lang::None))),
                "Some" => return Some(ValueTarget::Res(Res::Lang(Lang::Some))),
                _ => {}
            }
        }
        if matches!(owner, Ty::Cow(_) | Ty::String) && matches!(name, "Borrowed" | "Owned") {
            return Some(ValueTarget::Res(Res::Lang(if name == "Borrowed" {
                Lang::CowBorrowed
            } else {
                Lang::CowOwned
            })));
        }
        if matches!(
            owner,
            Ty::Vec(_)
                | Ty::Cow(_)
                | Ty::Signal(_)
                | Ty::Option(_)
                | Ty::ModelList(..)
                | Ty::ModelMap(..)
                | Ty::ModelSet(..)
        ) || matches!(owner, Ty::Int(_)) && matches!(name, "from" | "try_from")
            || matches!(owner, Ty::Float(_)) && name == "from"
        {
            return Some(ValueTarget::LangAssoc(owner, name.to_string()));
        }
        let shown = self.show(&owner);
        self.error(
            codes::NO_METHOD,
            span,
            format!("no associated item named `{name}` found for `{shown}`"),
        );
        None
    }

    /// The value a path denotes when used (not called).
    /// A framework function named as a value: rejected, with the closure
    /// that calls it instead.
    fn framework_fn_value(&mut self, path: &syn::Path, span: Span) {
        let shown = path
            .segments
            .iter()
            .map(|s| s.ident.unraw().to_string())
            .collect::<Vec<_>>()
            .join("::");
        self.push_diag(
            Diagnostic::error(
                codes::UNSUPPORTED_EXPR,
                span,
                "framework functions can only be called, not used as values",
            )
            .help(format!(
                "wrap the call in a closure, one parameter per argument: `|v| {shown}(v)`"
            )),
        );
    }

    fn value_of(
        &mut self,
        target: ValueTarget,
        path: &syn::Path,
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        match target {
            ValueTarget::Res(Res::Lang(Lang::None)) => {
                let inner = match expected.map(|t| self.shallow(t)) {
                    Some(Ty::Option(t)) => *t,
                    _ => self.vars.general(),
                };
                mk(
                    ExprKind::LangVariant {
                        variant: 0,
                        value: None,
                    },
                    Ty::Option(Box::new(inner)),
                    span,
                )
            }
            ValueTarget::Res(Res::Def(id)) => {
                let def = self.cx.def(id);
                match def.kind {
                    DefKind::Const => match self.cx.const_value(id) {
                        Some((ty, _)) => mk(ExprKind::Const(id), ty, span),
                        None => match self.cx.const_inline(id) {
                            Some(body) => self.inline_body(id, body),
                            None => err_expr(span),
                        },
                    },
                    DefKind::Static => match self.cx.const_value(id) {
                        Some((ty, _)) => mk(ExprKind::Static(id), ty, span),
                        None => match self.cx.const_inline(id) {
                            Some(body) => self.inline_body(id, body),
                            None => err_expr(span),
                        },
                    },
                    DefKind::Fn => {
                        let gargs: Vec<Ty> = self
                            .cx
                            .generic_params(id)
                            .iter()
                            .map(|_| self.vars.general())
                            .collect();
                        let sig = self.cx.fn_sig_with(id, None, &gargs);
                        let fid = if gargs.is_empty() {
                            self.cx.instance(id, None)
                        } else {
                            self.pending_instance(id, None, gargs)
                        };
                        mk(
                            ExprKind::FnPtr(fid),
                            Ty::FnPtr(sig.params, Box::new(sig.ret)),
                            span,
                        )
                    }
                    DefKind::Struct => {
                        let ty = self.adt_ty(id);
                        self.unit_ctor(ty, 0, span)
                    }
                    DefKind::Variant => {
                        let parent = def.parent.expect("variant parent");
                        let ItemNode::Variant { index } = def.node else {
                            return err_expr(span);
                        };
                        let ty = self.adt_ty(parent);
                        self.unit_ctor(ty, index, span)
                    }
                    DefKind::RoleFn => {
                        self.error(
                            codes::UNSUPPORTED_EXPR,
                            span,
                            "role functions (`#[compose]`, `#[system]`, ...) cannot be used as values",
                        );
                        err_expr(span)
                    }
                    _ => {
                        self.error(
                            codes::NOT_A_VALUE,
                            span,
                            format!("expected a value, found `{}`", def.name),
                        );
                        err_expr(span)
                    }
                }
            }
            ValueTarget::SelfCtor(t) => self.unit_ctor(t, 0, span),
            ValueTarget::Assoc(owner, item) => {
                let def = self.cx.def(item);
                if let Some(e) = self.bound_const(&owner, item, span) {
                    return e;
                }
                match def.kind {
                    DefKind::Const => match self.cx.const_value(item) {
                        Some((ty, _)) => mk(ExprKind::Const(item), ty, span),
                        None => match self.cx.const_inline(item) {
                            Some(body) => self.inline_body(item, body),
                            None => err_expr(span),
                        },
                    },
                    DefKind::Fn => {
                        let sig = self.cx.fn_sig(item, Some(&owner));
                        let fid = self.method_instance(item, owner);
                        mk(
                            ExprKind::FnPtr(fid),
                            Ty::FnPtr(sig.params, Box::new(sig.ret)),
                            span,
                        )
                    }
                    _ => err_expr(span),
                }
            }
            ValueTarget::ExternCall(owner, ns, id, item) => {
                // Associated constant: a zero-argument native call.
                match item {
                    mirui_schema::api::CallableRef::Const { item: c, .. } => {
                        let ty = self.cx.ty_from_ref(&c.ty, span);
                        mk(
                            ExprKind::Call {
                                callee: Callee::Native {
                                    namespace: ns,
                                    id,
                                    item,
                                },
                                args: Vec::new(),
                            },
                            ty,
                            span,
                        )
                    }
                    _ => {
                        if let Some(e) = self.native_fn_value(Some(&owner), ns, id, item, span) {
                            return e;
                        }
                        self.framework_fn_value(path, span);
                        err_expr(span)
                    }
                }
            }
            ValueTarget::ExternVariant(owner, v) => mk(
                ExprKind::Adt {
                    ty: owner.clone(),
                    variant: v,
                    fields: Vec::new(),
                },
                owner,
                span,
            ),
            ValueTarget::Res(Res::Lang(Lang::Some | Lang::Ok | Lang::Err)) => {
                self.error(
                    codes::ESCAPING_CLOSURE,
                    span,
                    "constructor functions cannot be used as values; call them directly",
                );
                err_expr(span)
            }
            ValueTarget::Res(Res::Extern(ExternRes::Callable(ns, id))) => {
                match self.cx.catalog.callable(ns, id) {
                    Some(item @ mirui_schema::api::CallableRef::ModuleConst { .. }) => {
                        self.native_call(ns, id, item, None, &[], span)
                    }
                    Some(mirui_schema::api::CallableRef::ComposeMount(desc)) => {
                        self.push_diag(
                            Diagnostic::error(
                                codes::UNSUPPORTED_EXPR,
                                span,
                                format!(
                                    "`{}` is a native `#[compose(export)]` and can only be called inside `ui!`",
                                    desc.name
                                ),
                            )
                            .help("move this call inside a `ui! { ... }` tree"),
                        );
                        err_expr(span)
                    }
                    Some(item) => {
                        if let Some(e) = self.native_fn_value(None, ns, id, item, span) {
                            return e;
                        }
                        self.framework_fn_value(path, span);
                        err_expr(span)
                    }
                    None => {
                        self.framework_fn_value(path, span);
                        err_expr(span)
                    }
                }
            }
            ValueTarget::TraitItem(..) | ValueTarget::LangAssoc(..) => {
                self.error(
                    codes::UNSUPPORTED_EXPR,
                    span,
                    format!(
                        "`{}` can only be called",
                        path.segments
                            .iter()
                            .map(|s| s.ident.unraw().to_string())
                            .collect::<Vec<_>>()
                            .join("::")
                    ),
                );
                err_expr(span)
            }
            _ => {
                self.error(codes::NOT_A_VALUE, span, "expected a value");
                err_expr(span)
            }
        }
    }

    fn unit_ctor(&mut self, ty: Ty, variant: u32, span: Span) -> Expr {
        if let Ty::Extern(x) = &ty
            && matches!(
                x.desc.kind,
                mirui_schema::api::TypeKind::Struct { fields: [], .. }
            )
        {
            return mk(
                ExprKind::Adt {
                    ty: ty.clone(),
                    variant: 0,
                    fields: Vec::new(),
                },
                ty,
                span,
            );
        }
        let Some(adt) = self.cx.adt_of(&ty) else {
            return err_expr(span);
        };
        let v = &adt.variants[variant as usize];
        if !v.fields.is_empty() {
            // Tuple constructors used as values would be fn items.
            self.error(
                codes::NOT_A_VALUE,
                span,
                format!("`{}` has fields; construct it with arguments", v.name),
            );
            return err_expr(span);
        }
        mk(
            ExprKind::Adt {
                ty: ty.clone(),
                variant,
                fields: Vec::new(),
            },
            ty,
            span,
        )
    }

    // ------------------------------------------------------------ struct literals

    fn struct_lit(&mut self, s: &syn::ExprStruct, _expected: Option<&Ty>) -> Expr {
        let span = self.span(s);
        let Some(target) = self.resolve_value_or_type_path(&s.path, span) else {
            for f in &s.fields {
                let _ = self.expr(&f.expr, None);
            }
            return err_expr(span);
        };
        let (ty, variant) = match target {
            ValueTarget::SelfCtor(t) => (t, 0u32),
            ValueTarget::Res(Res::Def(id)) => match self.cx.def(id).kind {
                DefKind::Struct => (self.adt_ty(id), 0),
                DefKind::Variant => {
                    let ItemNode::Variant { index } = self.cx.def(id).node else {
                        return err_expr(span);
                    };
                    let parent = self.cx.def(id).parent.expect("enum");
                    (self.adt_ty(parent), index)
                }
                _ => {
                    self.error(codes::NOT_A_TYPE, span, "expected a struct or variant");
                    return err_expr(span);
                }
            },
            ValueTarget::ExternVariant(t, v) => (t, v),
            _ => {
                self.error(codes::NOT_A_TYPE, span, "expected a struct or variant");
                return err_expr(span);
            }
        };
        // An opaque handle's fields are set on its base through setters.
        if let Ty::Extern(x) = &ty
            && matches!(x.desc.kind, mirui_schema::api::TypeKind::Opaque { .. })
        {
            let Some(rest) = &s.rest else {
                for f in &s.fields {
                    let _ = self.expr(&f.expr, None);
                }
                self.error(
                    codes::NOT_A_TYPE,
                    span,
                    format!(
                        "`{}` is a native handle; build it from a base value: `..{}::EMPTY`",
                        x.desc.name, x.desc.name
                    ),
                );
                return err_expr(span);
            };
            if s.fields.is_empty() {
                return self.expr(rest, Some(&ty));
            }
            let base = self.expr_coerce(rest, &ty);
            let t = self.fresh_ident("fields");
            let sets = s.fields.iter().map(|f| {
                let (m, e) = (&f.member, &f.expr);
                quote::quote!(#t.#m = #e;)
            });
            let block: syn::Expr = syn::parse_quote!({
                #(#sets)*
                #t
            });
            return self.with_bindings(vec![(t, base, true)], &block, Some(&ty), span);
        }
        let fields: Vec<FieldDef> = match &ty {
            Ty::Adt(_) | Ty::Generic(..) => match self.cx.adt_of(&ty) {
                Some(adt) => adt.variants[variant as usize].fields.clone(),
                None => return err_expr(span),
            },
            Ty::Extern(x) => {
                let descs: &[mirui_schema::api::FieldDesc] = match x.desc.kind {
                    mirui_schema::api::TypeKind::Struct { fields, .. } => fields,
                    mirui_schema::api::TypeKind::Enum { variants } => {
                        variants[variant as usize].fields
                    }
                    _ => &[],
                };
                descs
                    .iter()
                    .map(|d| FieldDef {
                        name: d.name.to_string(),
                        ty: self.cx.ty_from_ref(&d.ty, span),
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        let mut values: Vec<Option<Expr>> = vec![None; fields.len()];
        for fv in &s.fields {
            let name = match &fv.member {
                syn::Member::Named(n) => n.unraw().to_string(),
                syn::Member::Unnamed(i) => i.index.to_string(),
            };
            match fields.iter().position(|f| f.name == name) {
                Some(i) => {
                    let t = fields[i].ty.clone();
                    values[i] = Some(self.expr_coerce(&fv.expr, &t));
                }
                None => {
                    self.error(
                        codes::NO_FIELD,
                        self.span(&fv.member),
                        format!("no field `{name}` in `{}`", self.cx.ty_name(&ty)),
                    );
                    let _ = self.expr(&fv.expr, None);
                }
            }
        }
        let mut stmts = Vec::new();
        if let Some(rest) = &s.rest {
            let base = self.expr_coerce(rest, &ty);
            let tmp = self.fresh_ident("base");
            self.scopes.push(Vec::new());
            let (stmt, local) = self.temp_stmt(&tmp, base, false);
            self.scopes.pop();
            stmts.push(stmt);
            for (i, v) in values.iter_mut().enumerate() {
                if v.is_none() {
                    let base = mk(ExprKind::Local(local), ty.clone(), span);
                    *v = Some(mk(
                        ExprKind::Field(Box::new(base), i as u32),
                        fields[i].ty.clone(),
                        span,
                    ));
                }
            }
        }
        let mut out = Vec::new();
        for (i, v) in values.into_iter().enumerate() {
            match v {
                Some(v) => out.push(v),
                None => {
                    self.error(
                        codes::MISSING_FIELD,
                        span,
                        format!("missing field `{}` in initializer", fields[i].name),
                    );
                    out.push(err_expr(span));
                }
            }
        }
        let adt = mk(
            ExprKind::Adt {
                ty: ty.clone(),
                variant,
                fields: out,
            },
            ty.clone(),
            span,
        );
        if stmts.is_empty() {
            adt
        } else {
            mk(
                ExprKind::Block(Block {
                    stmts,
                    tail: Some(Box::new(adt)),
                }),
                ty,
                span,
            )
        }
    }

    fn resolve_value_or_type_path(&mut self, path: &syn::Path, span: Span) -> Option<ValueTarget> {
        let segs: Vec<String> = path
            .segments
            .iter()
            .map(|s| s.ident.unraw().to_string())
            .collect();
        if segs.len() == 1 && segs[0] == "Self" {
            return self.self_ty.clone().map(ValueTarget::SelfCtor);
        }
        if let Some(pr) = self.cx.res.resolve_segments(self.module, &segs, Ns::Type)
            && pr.consumed == segs.len()
        {
            if let Res::Def(id) = pr.res
                && self.cx.def(id).kind == DefKind::Struct
            {
                return Some(ValueTarget::Res(pr.res));
            }
            if let Res::Def(id) = pr.res
                && self.cx.def(id).kind == DefKind::TypeAlias
            {
                let ItemNode::TypeAlias(t) = &self.cx.def(id).node else {
                    return None;
                };
                let d = self.cx.def(id);
                let ty = self.cx.lower_ty(d.module, None, t, d.file, None);
                return Some(ValueTarget::SelfCtor(ty));
            }
            // A native value struct, or a native handle built from a base
            // value (`T { a, ..base }`).
            if let Res::Extern(ExternRes::Type(ns, desc)) = pr.res
                && matches!(
                    desc.kind,
                    mirui_schema::api::TypeKind::Opaque { .. }
                        | mirui_schema::api::TypeKind::Struct { .. }
                )
            {
                return Some(ValueTarget::SelfCtor(self.cx.extern_ty(ns, desc)));
            }
        }
        self.resolve_value_path(path, span)
    }

    // ------------------------------------------------------------ calls

    fn call(&mut self, c: &syn::ExprCall, expected: Option<&Ty>) -> Expr {
        let span = self.span(c);
        let syn::Expr::Path(p) = c.func.as_ref() else {
            // Call through a fn-pointer valued expression.
            let f = self.expr(&c.func, None);
            return self.indirect_call(f, &c.args, span);
        };
        if p.qself.is_some() {
            let Some(target) = self.qualified_target(p, span) else {
                self.discard_args(&c.args);
                return err_expr(span);
            };
            let args: Vec<&syn::Expr> = c.args.iter().collect();
            return self.call_target(target, &p.path, &args, expected, span);
        }
        let segs: Vec<String> = p
            .path
            .segments
            .iter()
            .map(|s| s.ident.unraw().to_string())
            .collect();
        if segs.len() == 1 {
            if let Some(id) = self.lookup_local(&segs[0]) {
                let ty = self.locals[id.0 as usize].ty.clone();
                let f = mk(ExprKind::Local(id), ty, span);
                return self.indirect_call(f, &c.args, span);
            }
            if segs[0] == "id"
                && self.id_lookups
                && let Some(e) = self.id_lookup(c, span)
            {
                return e;
            }
            if segs[0] == "__variant_index" && c.args.len() == 1 {
                let a = self.expr(&c.args[0], None);
                let a = self.place_auto_deref(a);
                return mk(
                    ExprKind::VariantIndex(Box::new(a)),
                    Ty::Int(IntTy::U32),
                    span,
                );
            }
        }
        // `Into::into(x)` is `x.into()`: conversions go through `From` of
        // the target type.
        if let ["Into", "into"] | ["core" | "std", "convert", "Into", "into"] =
            segs.iter().map(String::as_str).collect::<Vec<_>>()[..]
            && let [x] = c.args.iter().collect::<Vec<_>>()[..]
            && (segs.len() > 2
                || self
                    .cx
                    .res
                    .resolve_segments(self.module, &segs[..1], Ns::Type)
                    .is_none())
        {
            let sp = c.span();
            let m: syn::ExprMethodCall = syn::parse_quote_spanned!(sp=> (#x).into());
            return self.method_call(&m, expected);
        }
        if let ["core" | "std", "array", "from_fn"] =
            segs.iter().map(String::as_str).collect::<Vec<_>>()[..]
            && let [f] = c.args.iter().collect::<Vec<_>>()[..]
        {
            return self.array_from_fn(f, expected, span);
        }
        // `T(a, ..)` of a native tuple struct: its fields by position.
        if let Some(pr) = self.cx.res.resolve_segments(self.module, &segs, Ns::Type)
            && pr.consumed == segs.len()
            && let Res::Extern(ExternRes::Type(_, desc)) = pr.res
            && let mirui_schema::api::TypeKind::Struct {
                shape: mirui_schema::api::Shape::Tuple,
                ..
            } = desc.kind
            && self
                .cx
                .res
                .resolve_segments(self.module, &segs, Ns::Value)
                .is_none_or(|v| v.consumed != segs.len())
        {
            let path = &p.path;
            let members = (0..c.args.len()).map(syn::Index::from);
            let args = c.args.iter();
            let sp = c.span();
            let lit: syn::ExprStruct =
                syn::parse_quote_spanned!(sp=> #path { #(#members: #args),* });
            return self.struct_lit(&lit, expected);
        }
        let Some(target) = self.resolve_value_path(&p.path, span) else {
            self.discard_args(&c.args);
            return err_expr(span);
        };
        let args: Vec<&syn::Expr> = c.args.iter().collect();
        self.call_target(target, &p.path, &args, expected, span)
    }

    /// `core::array::from_fn(f)`: the array of `f(0)`, `f(1)`, .. in
    /// order, its type `[T; N]` from the context.
    fn array_from_fn(&mut self, f: &syn::Expr, expected: Option<&Ty>, span: Span) -> Expr {
        let expected = expected.map(|t| self.shallow(t));
        let Some(Ty::Array(_, n)) = expected else {
            self.push_diag(
                Diagnostic::error(
                    codes::TYPE_ANNOTATIONS_NEEDED,
                    span,
                    "type annotations needed for the array `core::array::from_fn` builds",
                )
                .help("give the array type, e.g. `let a: [T; N] = core::array::from_fn(..);`"),
            );
            self.discard_args(std::iter::once(f));
            return err_expr(span);
        };
        let sp = f.span();
        let mut elems = Vec::with_capacity(n as usize);
        for i in 0..n as usize {
            match super::builtin::inline_call(f, &[quote::quote_spanned!(sp=> #i)], sp) {
                Ok(e) => elems.push(e),
                Err(m) => return self.closure_arg_error(span, m),
            }
        }
        let array: syn::Expr = syn::parse_quote_spanned!(sp=> [#(#elems),*]);
        self.expr(&array, expected.as_ref())
    }

    fn indirect_call(
        &mut self,
        f: Expr,
        args: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Expr {
        let f = match self.call_closure_value(f, &args.iter().collect::<Vec<_>>(), span) {
            Ok(call) => return call,
            Err(f) => *f,
        };
        match self.shallow(&f.ty) {
            Ty::FnPtr(ps, r) => {
                if ps.len() != args.len() {
                    self.error(
                        codes::WRONG_ARG_COUNT,
                        span,
                        format!(
                            "this function takes {} arguments but {} were supplied",
                            ps.len(),
                            args.len()
                        ),
                    );
                    return err_expr(span);
                }
                let args: Vec<Expr> = args
                    .iter()
                    .zip(ps.iter())
                    .map(|(a, t)| self.expr_coerce(a, t))
                    .collect();
                for arg in &args {
                    if is_row_arg(arg) {
                        self.push_diag(
                            Diagnostic::error(
                                codes::UNSUPPORTED_EXPR,
                                arg.span,
                                "cannot pass a component row to a function pointer",
                            )
                            .help(
                                "call the helper function directly (e.g. `helper(row)`) instead \
                                 of through a `fn` pointer, or pass a value copy",
                            ),
                        );
                        return err_expr(span);
                    }
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Indirect(Box::new(f)),
                        args,
                    },
                    *r,
                    span,
                )
            }
            Ty::Error => err_expr(span),
            other => {
                let shown = self.show(&other);
                self.error(
                    codes::NOT_CALLABLE,
                    span,
                    format!("`{shown}` is not callable"),
                );
                err_expr(span)
            }
        }
    }

    /// Lower `&Cow<'static, [elem]>` to `&[elem]` via a `match`:
    /// `Cow::Borrowed(s) => s`, `Cow::Owned(ref v) => Unsize(v)`.
    pub(super) fn cow_as_slice(&mut self, ref_cow: Expr, elem: Ty, span: Span) -> Expr {
        let slice_ty = Ty::Ref(false, Box::new(Ty::Slice(Box::new(elem.clone()))));
        let vec_ty = Ty::Vec(Box::new(elem.clone()));
        let ref_vec_ty = Ty::Ref(false, Box::new(vec_ty.clone()));
        let cow_ty = Ty::Cow(Box::new(elem));
        let s_local = self.new_local("__cow_s", slice_ty.clone(), false, span);
        let v_local = self.new_local("__cow_v", ref_vec_ty.clone(), false, span);
        let scrut = mk(ExprKind::Deref(Box::new(ref_cow)), cow_ty.clone(), span);
        mk(
            ExprKind::Match {
                scrutinee: Box::new(scrut),
                arms: vec![
                    Arm {
                        pat: Pat {
                            kind: PatKind::LangVariant {
                                variant: 0,
                                value: Some(Box::new(Pat {
                                    kind: PatKind::Binding {
                                        local: s_local,
                                        by_ref: None,
                                        sub: None,
                                    },
                                    ty: slice_ty.clone(),
                                    span,
                                })),
                            },
                            ty: cow_ty.clone(),
                            span,
                        },
                        guard: None,
                        body: mk(ExprKind::Local(s_local), slice_ty.clone(), span),
                    },
                    Arm {
                        pat: Pat {
                            kind: PatKind::LangVariant {
                                variant: 1,
                                value: Some(Box::new(Pat {
                                    kind: PatKind::Binding {
                                        local: v_local,
                                        by_ref: Some(false),
                                        sub: None,
                                    },
                                    ty: vec_ty,
                                    span,
                                })),
                            },
                            ty: cow_ty,
                            span,
                        },
                        guard: None,
                        body: mk(
                            ExprKind::Unsize(Box::new(mk(
                                ExprKind::Local(v_local),
                                ref_vec_ty,
                                span,
                            ))),
                            slice_ty.clone(),
                            span,
                        ),
                    },
                ],
            },
            slice_ty,
            span,
        )
    }

    /// Lower `Clone::clone` on `&Cow<'static, [elem]>`.
    pub(super) fn cow_clone(&mut self, ref_cow: Expr, elem: Ty, span: Span) -> Expr {
        let slice_ty = Ty::Ref(false, Box::new(Ty::Slice(Box::new(elem.clone()))));
        let vec_ty = Ty::Vec(Box::new(elem.clone()));
        let ref_vec_ty = Ty::Ref(false, Box::new(vec_ty.clone()));
        let cow_ty = Ty::Cow(Box::new(elem));
        let s_local = self.new_local("__cow_s", slice_ty.clone(), false, span);
        let v_local = self.new_local("__cow_v", ref_vec_ty.clone(), false, span);
        let scrut = mk(ExprKind::Deref(Box::new(ref_cow)), cow_ty.clone(), span);
        mk(
            ExprKind::Match {
                scrutinee: Box::new(scrut),
                arms: vec![
                    Arm {
                        pat: Pat {
                            kind: PatKind::LangVariant {
                                variant: 0,
                                value: Some(Box::new(Pat {
                                    kind: PatKind::Binding {
                                        local: s_local,
                                        by_ref: None,
                                        sub: None,
                                    },
                                    ty: slice_ty.clone(),
                                    span,
                                })),
                            },
                            ty: cow_ty.clone(),
                            span,
                        },
                        guard: None,
                        body: mk(
                            ExprKind::LangVariant {
                                variant: 0,
                                value: Some(Box::new(mk(ExprKind::Local(s_local), slice_ty, span))),
                            },
                            cow_ty.clone(),
                            span,
                        ),
                    },
                    Arm {
                        pat: Pat {
                            kind: PatKind::LangVariant {
                                variant: 1,
                                value: Some(Box::new(Pat {
                                    kind: PatKind::Binding {
                                        local: v_local,
                                        by_ref: Some(false),
                                        sub: None,
                                    },
                                    ty: vec_ty.clone(),
                                    span,
                                })),
                            },
                            ty: cow_ty.clone(),
                            span,
                        },
                        guard: None,
                        body: mk(
                            ExprKind::LangVariant {
                                variant: 1,
                                value: Some(Box::new(mk(
                                    ExprKind::Call {
                                        callee: Callee::Intrinsic("Vec::clone".into()),
                                        args: vec![mk(ExprKind::Local(v_local), ref_vec_ty, span)],
                                    },
                                    vec_ty,
                                    span,
                                ))),
                            },
                            cow_ty.clone(),
                            span,
                        ),
                    },
                ],
            },
            cow_ty,
            span,
        )
    }

    pub fn call_target(
        &mut self,
        target: ValueTarget,
        path: &syn::Path,
        args: &[&syn::Expr],
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        match target {
            ValueTarget::Res(Res::Lang(l @ (Lang::CowBorrowed | Lang::CowOwned))) => {
                if args.len() != 1 {
                    self.error(codes::WRONG_ARG_COUNT, span, "expected 1 argument");
                    return err_expr(span);
                }
                let exp = expected.map(|t| self.shallow(t));
                match l {
                    Lang::CowBorrowed => {
                        if matches!(exp, Some(Ty::String))
                            || matches!(&exp, Some(Ty::Ref(_, inner)) if **inner == Ty::Str)
                        {
                            let v = self.expr_coerce(args[0], &Ty::Ref(false, Box::new(Ty::Str)));
                            return if matches!(exp, Some(Ty::String)) {
                                mk(
                                    ExprKind::Call {
                                        callee: Callee::Intrinsic("str::to_string".into()),
                                        args: vec![v],
                                    },
                                    Ty::String,
                                    span,
                                )
                            } else {
                                v
                            };
                        }
                        if let Some(Ty::Cow(elem)) = exp {
                            let slice_ty = Ty::Ref(false, Box::new(Ty::Slice(elem.clone())));
                            let v = self.expr_coerce(args[0], &slice_ty);
                            return mk(
                                ExprKind::LangVariant {
                                    variant: 0,
                                    value: Some(Box::new(v)),
                                },
                                Ty::Cow(elem),
                                span,
                            );
                        }
                        let v = self.expr(args[0], None);
                        let vt = self.shallow(&v.ty);
                        if matches!(&vt, Ty::Ref(_, inner) if **inner == Ty::Str) {
                            return mk(
                                ExprKind::Call {
                                    callee: Callee::Intrinsic("str::to_string".into()),
                                    args: vec![v],
                                },
                                Ty::String,
                                span,
                            );
                        }
                        let elem = match &vt {
                            Ty::Ref(_, inner) => match self.shallow(inner) {
                                Ty::Slice(e) | Ty::Array(e, _) | Ty::Vec(e) => *e,
                                _ => self.vars.general(),
                            },
                            _ => self.vars.general(),
                        };
                        let slice_ty = Ty::Ref(false, Box::new(Ty::Slice(Box::new(elem.clone()))));
                        let v = self.coerce(v, &slice_ty);
                        mk(
                            ExprKind::LangVariant {
                                variant: 0,
                                value: Some(Box::new(v)),
                            },
                            Ty::Cow(Box::new(elem)),
                            span,
                        )
                    }
                    Lang::CowOwned => {
                        if matches!(exp, Some(Ty::String)) {
                            return self.expr_coerce(args[0], &Ty::String);
                        }
                        if let Some(Ty::Cow(elem)) = exp {
                            let vec_ty = Ty::Vec(elem.clone());
                            let v = self.expr_coerce(args[0], &vec_ty);
                            return mk(
                                ExprKind::LangVariant {
                                    variant: 1,
                                    value: Some(Box::new(v)),
                                },
                                Ty::Cow(elem),
                                span,
                            );
                        }
                        let v = self.expr(args[0], None);
                        let vt = self.shallow(&v.ty);
                        if matches!(vt, Ty::String) {
                            return v;
                        }
                        let elem = match vt {
                            Ty::Vec(e) => *e,
                            _ => self.vars.general(),
                        };
                        let vec_ty = Ty::Vec(Box::new(elem.clone()));
                        let v = self.coerce(v, &vec_ty);
                        mk(
                            ExprKind::LangVariant {
                                variant: 1,
                                value: Some(Box::new(v)),
                            },
                            Ty::Cow(Box::new(elem)),
                            span,
                        )
                    }
                    _ => unreachable!(),
                }
            }
            ValueTarget::Res(Res::Lang(l @ (Lang::Some | Lang::Ok | Lang::Err))) => {
                if args.len() != 1 {
                    self.error(codes::WRONG_ARG_COUNT, span, "expected 1 argument");
                    return err_expr(span);
                }
                let exp = expected.map(|t| self.shallow(t));
                let (inner_exp, ty_of): (Option<Ty>, Box<dyn Fn(Ty, &mut Vars) -> Ty>) = match l {
                    Lang::Some => (
                        exp.and_then(|t| match t {
                            Ty::Option(i) => Some(*i),
                            _ => None,
                        }),
                        Box::new(|v, _| Ty::Option(Box::new(v))),
                    ),
                    Lang::Ok => {
                        let (o, e) = match exp {
                            Some(Ty::Result(o, e)) => (Some(*o), Some(*e)),
                            _ => (None, None),
                        };
                        let e2 = e;
                        (
                            o,
                            Box::new(move |v, vars: &mut Vars| {
                                Ty::Result(
                                    Box::new(v),
                                    Box::new(e2.clone().unwrap_or_else(|| vars.general())),
                                )
                            }),
                        )
                    }
                    _ => {
                        let (o, e) = match exp {
                            Some(Ty::Result(o, e)) => (Some(*o), Some(*e)),
                            _ => (None, None),
                        };
                        let o2 = o;
                        (
                            e,
                            Box::new(move |v, vars: &mut Vars| {
                                Ty::Result(
                                    Box::new(o2.clone().unwrap_or_else(|| vars.general())),
                                    Box::new(v),
                                )
                            }),
                        )
                    }
                };
                let v = match &inner_exp {
                    Some(t) => self.expr_coerce(args[0], t),
                    None => self.expr(args[0], None),
                };
                let ty = ty_of(v.ty.clone(), &mut self.vars);
                let variant = match l {
                    Lang::Some => 1,
                    Lang::Ok => 0,
                    _ => 1,
                };
                mk(
                    ExprKind::LangVariant {
                        variant,
                        value: Some(Box::new(v)),
                    },
                    ty,
                    span,
                )
            }
            ValueTarget::Res(Res::Def(id)) => {
                let def = self.cx.def(id);
                match def.kind {
                    DefKind::Fn => {
                        let turbofish = self.turbofish(path);
                        self.call_fn_with(id, None, None, args, turbofish, span)
                    }
                    DefKind::Struct => {
                        let ty = self.adt_ty(id);
                        self.tuple_ctor(ty, 0, args, span)
                    }
                    DefKind::Variant => {
                        let ItemNode::Variant { index } = def.node else {
                            return err_expr(span);
                        };
                        let ty = self.adt_ty(def.parent.expect("enum"));
                        self.tuple_ctor(ty, index, args, span)
                    }
                    DefKind::Const | DefKind::Static => {
                        let f = self.value_of(ValueTarget::Res(Res::Def(id)), path, None, span);
                        let p: syn::punctuated::Punctuated<syn::Expr, syn::Token![,]> =
                            args.iter().map(|a| (*a).clone()).collect();
                        self.indirect_call(f, &p, span)
                    }
                    DefKind::RoleFn => {
                        self.error(
                            codes::UNSUPPORTED_EXPR,
                            span,
                            "role functions (`#[compose]`, `#[system]`, ...) cannot be called directly",
                        );
                        err_expr(span)
                    }
                    _ => {
                        self.error(
                            codes::NOT_CALLABLE,
                            span,
                            format!("`{}` is not a function", def.name),
                        );
                        err_expr(span)
                    }
                }
            }
            ValueTarget::SelfCtor(t) => self.tuple_ctor(t, 0, args, span),
            ValueTarget::Assoc(owner, item) => {
                if self.cx.def(item).kind != DefKind::Fn {
                    self.error(codes::NOT_CALLABLE, span, "not a function");
                    return err_expr(span);
                }
                self.call_fn(item, Some(owner), None, args, span)
            }
            ValueTarget::TraitItem(tr, name) => {
                self.trait_static_call(tr, &name, args, expected, span)
            }
            ValueTarget::LangAssoc(owner, name) => {
                self.lang_assoc_call(owner, &name, args, expected, span)
            }
            ValueTarget::ExternCall(owner, ns, id, item) => {
                if let Some(e) = self.described_from_call(&owner, &item, args, span) {
                    return e;
                }
                if let Ty::Extern(x) = &owner
                    && x.arg.is_none()
                    && let mirui_schema::api::CallableRef::Method { item: f, .. } = item
                    && f.receiver == mirui_schema::api::Receiver::None
                {
                    let candidates = self.cx.extern_instantiations(x, f.name);
                    if !candidates.is_empty() {
                        return self.instantiated_call(x, candidates, args, expected, span);
                    }
                }
                if let Ty::Model(m) = owner
                    && !m.args.is_empty()
                {
                    return self.native_call_with(ns, id, item, None, args, Some(m.args), span);
                }
                self.native_call(ns, id, item, None, args, span)
            }
            ValueTarget::ExternVariant(owner, v) => {
                let Ty::Extern(x) = &owner else {
                    return err_expr(span);
                };
                let fields = match x.desc.kind {
                    mirui_schema::api::TypeKind::Enum { variants } => variants[v as usize].fields,
                    _ => &[],
                };
                if fields.len() != args.len() {
                    self.error(codes::WRONG_ARG_COUNT, span, "wrong number of fields");
                    return err_expr(span);
                }
                let vals = fields
                    .iter()
                    .zip(args.iter())
                    .map(|(f, a)| {
                        let t = self.cx.ty_from_ref(&f.ty, span);
                        self.expr_coerce(a, &t)
                    })
                    .collect();
                mk(
                    ExprKind::Adt {
                        ty: owner.clone(),
                        variant: v,
                        fields: vals,
                    },
                    owner,
                    span,
                )
            }
            ValueTarget::Res(Res::Extern(ExternRes::Callable(ns, id))) => {
                match self.cx.catalog.callable(ns, id) {
                    Some(item @ mirui_schema::api::CallableRef::Fn { .. }) => {
                        let turbofish = self.turbofish(path);
                        self.native_call_with(ns, id, item, None, args, turbofish, span)
                    }
                    Some(mirui_schema::api::CallableRef::ComposeMount(desc)) => {
                        self.push_diag(
                            Diagnostic::error(
                                codes::UNSUPPORTED_EXPR,
                                span,
                                format!(
                                    "`{}` is a native `#[compose(export)]` and can only be called inside `ui!`",
                                    desc.name
                                ),
                            )
                            .help("move this call inside a `ui! { ... }` tree"),
                        );
                        err_expr(span)
                    }
                    _ => {
                        self.error(codes::NOT_CALLABLE, span, "expected a function");
                        err_expr(span)
                    }
                }
            }
            _ => {
                self.error(codes::NOT_CALLABLE, span, "expected a function");
                err_expr(span)
            }
        }
    }

    fn tuple_ctor(&mut self, ty: Ty, variant: u32, args: &[&syn::Expr], span: Span) -> Expr {
        if let Ty::Extern(x) = &ty
            && let mirui_schema::api::TypeKind::Struct { fields, .. } = x.desc.kind
        {
            if fields.len() != args.len() {
                self.error(
                    codes::WRONG_ARG_COUNT,
                    span,
                    format!(
                        "`{}` takes {} field(s) but {} were supplied",
                        x.desc.name,
                        fields.len(),
                        args.len()
                    ),
                );
                return err_expr(span);
            }
            let vals = fields
                .iter()
                .zip(args.iter())
                .map(|(f, a)| {
                    let t = self.cx.ty_from_ref(&f.ty, span);
                    self.expr_coerce(a, &t)
                })
                .collect();
            return mk(
                ExprKind::Adt {
                    ty: ty.clone(),
                    variant: 0,
                    fields: vals,
                },
                ty,
                span,
            );
        }
        let Some(adt) = self.cx.adt_of(&ty) else {
            return err_expr(span);
        };
        let fields = &adt.variants[variant as usize].fields;
        if fields.len() != args.len() {
            self.error(
                codes::WRONG_ARG_COUNT,
                span,
                format!(
                    "`{}` takes {} field(s) but {} were supplied",
                    adt.variants[variant as usize].name,
                    fields.len(),
                    args.len()
                ),
            );
            return err_expr(span);
        }
        let vals = fields
            .iter()
            .zip(args.iter())
            .map(|(f, a)| self.expr_coerce(a, &f.ty))
            .collect();
        mk(
            ExprKind::Adt {
                ty: ty.clone(),
                variant,
                fields: vals,
            },
            ty,
            span,
        )
    }

    /// Explicit type arguments on the last segment of a path (`f::<T>`).
    pub fn turbofish(&mut self, path: &syn::Path) -> Option<Vec<Ty>> {
        let syn::PathArguments::AngleBracketed(a) = &path.segments.last()?.arguments else {
            return None;
        };
        Some(
            a.args
                .iter()
                .filter_map(|g| self.turbofish_arg(g))
                .collect(),
        )
    }

    /// Call a module / prelude function with already-lowered receiver (if any).
    pub fn call_fn(
        &mut self,
        item: DefId,
        self_ty: Option<Ty>,
        receiver: Option<Expr>,
        args: &[&syn::Expr],
        span: Span,
    ) -> Expr {
        self.call_fn_with(item, self_ty, receiver, args, None, span)
    }

    /// [`Self::call_fn`] with explicit type arguments for a generic function.
    pub fn call_fn_with(
        &mut self,
        item: DefId,
        self_ty: Option<Ty>,
        receiver: Option<Expr>,
        args: &[&syn::Expr],
        turbofish: Option<Vec<Ty>>,
        span: Span,
    ) -> Expr {
        let Some(gargs) = self.call_generics(item, turbofish, span) else {
            return err_expr(span);
        };
        self.bind_impl_args(item, self_ty.as_ref(), &gargs);
        self.seed_fn_bounds(item, &gargs);
        let sig = self.cx.fn_sig_with(item, self_ty.as_ref(), &gargs);
        let given = args.len() + receiver.is_some() as usize;
        if sig.params.len() != given {
            self.error(
                codes::WRONG_ARG_COUNT,
                span,
                format!(
                    "`{}` takes {} argument(s) but {} were supplied",
                    self.cx.def(item).name,
                    sig.params.len() - receiver.is_some() as usize,
                    args.len()
                ),
            );
            return err_expr(span);
        }
        let mut lowered = Vec::new();
        let mut params = sig.params.iter();
        if let Some(r) = receiver {
            params.next();
            lowered.push(r);
        }
        for (a, t) in args.iter().zip(params) {
            lowered.push(self.expr_coerce(a, t));
        }
        if self.reject_unclaimed_iter_args(&lowered) {
            return err_expr(span);
        }
        // `T::from(0.5)` / `From::from(0.5)` with an unsuffixed numeric
        // literal picks the single matching numeric `From` impl (e.g.
        // `From<f32>`) before float/int fallback defaults to `f64`/`i32`.
        if let Some(st) = self_ty.as_ref()
            && self.cx.def(item).parent == self.cx.lang_trait("From")
            && self.cx.def(item).name == "from"
            && let [arg_ty] = gargs.as_slice()
            && let Some(pick) = self.literal_type_for_into(arg_ty, Some(st))
        {
            self.vars.unify(arg_ty, &pick);
        }
        let sig = self.settle_projections(item, self_ty.as_ref(), &gargs, sig);
        if self.in_const
            && !self.cx.def(item).attrs.is_const_fn
            && !self.cx.def(item).attrs.intrinsic
        {
            self.error(
                codes::NOT_CONST,
                span,
                format!(
                    "cannot call non-const fn `{}` in a constant context",
                    self.cx.def(item).name
                ),
            );
        }
        self.note_iterator_call(item, self_ty.as_ref(), span);
        let def = self.cx.def(item);
        let mut row_params: Vec<Option<super::RowParam>> = Vec::new();
        if !def.attrs.intrinsic {
            let mut any_row = false;
            row_params.resize(lowered.len(), None);
            for (i, arg) in lowered.iter_mut().enumerate() {
                if let Some(param_ty) = sig.params.get(i)
                    && matches!(self.shallow(param_ty), Ty::Ref(..))
                    && is_row_arg(arg)
                {
                    let taken = std::mem::replace(arg, mk(ExprKind::Error, Ty::Error, arg.span));
                    if let Some((rp, entity_expr)) = self.extract_row_arg(taken) {
                        row_params[i] = Some(rp);
                        *arg = entity_expr;
                        any_row = true;
                    }
                }
            }
            if !any_row {
                row_params.clear();
            }
        }
        let def = self.cx.def(item);
        let callee = if def.attrs.intrinsic {
            let owner = match self.cx.self_ty_of(item, self_ty.as_ref()) {
                Some(t) => self.cx.ty_name(&t),
                None => String::new(),
            };
            Callee::Intrinsic(if owner.is_empty() {
                def.name.clone()
            } else {
                format!("{owner}::{}", def.name)
            })
        } else if !gargs.is_empty() || self_ty.as_ref().is_some_and(Ty::contains_infer) {
            // A method of a type still being inferred is named once it is known.
            Callee::Fn(self.pending_instance_with_rows(item, self_ty, gargs, row_params))
        } else {
            Callee::Fn(
                self.cx
                    .instance_with_rows(item, self_ty, Vec::new(), row_params),
            )
        };
        mk(
            ExprKind::Call {
                callee,
                args: lowered,
            },
            sig.ret,
            span,
        )
    }

    /// Rewrite a component-row argument expression (`ComponentRow`, a lent-row
    /// block such as `ctx.style()`, or a reborrow `&*row` / `&mut *row`) into
    /// its `(RowParam, entity_expr)` pair for a row-specialized helper call.
    fn extract_row_arg(&mut self, arg: Expr) -> Option<(super::RowParam, Expr)> {
        let mutable = matches!(self.shallow(&arg.ty), Ty::Ref(true, _));
        let span = arg.span;
        let entity_ty = self.entity_ty(span)?;
        let (comp, entity_expr) = rewrite_row_to_entity(arg, &entity_ty)?;
        Some((super::RowParam { comp, mutable }, entity_expr))
    }

    /// `Trait::method(args)`: `Self` comes from the first argument or the expected type.
    fn trait_static_call(
        &mut self,
        tr: DefId,
        name: &str,
        args: &[&syn::Expr],
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        let Some(&item) = self
            .cx
            .impl_items(tr)
            .iter()
            .find(|&&i| self.cx.def(i).name == name)
        else {
            self.error(
                codes::NO_METHOD,
                span,
                format!("no method `{name}` in trait `{}`", self.cx.def(tr).name),
            );
            return err_expr(span);
        };
        let has_receiver = matches!(&self.cx.def(item).node, ItemNode::Fn { sig, .. } if matches!(sig.inputs.first(), Some(syn::FnArg::Receiver(_))));
        let (self_ty, receiver) = if has_receiver && !args.is_empty() {
            let r = self.expr(args[0], None);
            let t = self.shallow(&r.ty);
            let st = match &t {
                Ty::Ref(_, inner) => self.shallow(inner),
                other => other.clone(),
            };
            (st, Some(r))
        } else {
            match expected.map(|t| self.shallow(t)) {
                Some(t) if !matches!(t, Ty::Infer(_)) => (t, None),
                _ => {
                    self.error(
                        codes::TYPE_ANNOTATIONS_NEEDED,
                        span,
                        format!(
                            "cannot infer the type for `{}::{name}`",
                            self.cx.def(tr).name
                        ),
                    );
                    return err_expr(span);
                }
            }
        };
        if let Some(e) = self.builtin_trait_call(tr, name, &self_ty, receiver.clone(), span) {
            return e;
        }
        // `Trait::f(..)` on a native type: its described impl of the trait.
        if let Ty::Extern(x) = &self_ty
            && let Some(entry) = self.cx.extern_method(x, name)
        {
            if receiver.is_none()
                && let Some(e) = self.described_from_call(&self_ty, &entry.item, args, span)
            {
                return e;
            }
            let rest = if receiver.is_some() { &args[1..] } else { args };
            return self.native_call(
                entry.namespace,
                entry.id.unwrap_or(0),
                entry.item,
                receiver,
                rest,
                span,
            );
        }
        let Some((found, _)) = self.cx.trait_item_in(&self_ty, Some(tr), name) else {
            let shown = self.show(&self_ty);
            self.error(
                codes::NO_METHOD,
                span,
                format!("`{shown}` does not implement `{}`", self.cx.def(tr).name),
            );
            return err_expr(span);
        };
        let rest: Vec<&syn::Expr> = if receiver.is_some() {
            args[1..].to_vec()
        } else {
            args.to_vec()
        };
        let receiver = receiver.map(|r| {
            let sig = self.cx.fn_sig(found, Some(&self_ty));
            let t = sig.params[0].clone();
            self.coerce(r, &t)
        });
        self.call_fn(found, Some(self_ty), receiver, &rest, span)
    }

    // ------------------------------------------------------------ misc

    pub fn check_irrefutable(&mut self, pat: &Pat) {
        // `refutable` is a quick structural test; the exhaustiveness check
        // accepts patterns such as `(true | false, _)` it cannot see through.
        if self.refutable(pat) && !self.pattern_is_irrefutable(pat) {
            self.error(
                codes::REFUTABLE_PATTERN,
                pat.span,
                "refutable pattern in a `let` binding or parameter",
            );
        }
    }

    fn refutable(&self, pat: &Pat) -> bool {
        match &pat.kind {
            PatKind::Wild => false,
            PatKind::Binding { sub, .. } => sub.as_ref().is_some_and(|s| self.refutable(s)),
            PatKind::Lit(_) | PatKind::Range { .. } | PatKind::LangVariant { .. } => true,
            PatKind::Tuple(ps) => ps.iter().any(|p| self.refutable(p)),
            PatKind::Adt { fields, .. } => {
                let multi = match self.vars.shallow(&pat.ty) {
                    Ty::Adt(id) | Ty::Generic(id, _) => {
                        self.cx.def(id).kind == DefKind::Enum && {
                            match &self.cx.def(id).node {
                                ItemNode::Enum { variants, .. } => variants.len() > 1,
                                _ => true,
                            }
                        }
                    }
                    Ty::Extern(x) => {
                        matches!(x.desc.kind, mirui_schema::api::TypeKind::Enum { variants } if variants.len() > 1)
                    }
                    _ => false,
                };
                multi || fields.iter().any(|(_, p)| self.refutable(p))
            }
            PatKind::Deref(p) => self.refutable(p),
            PatKind::Slice {
                rest,
                prefix,
                suffix,
            } => {
                matches!(self.vars.shallow(&pat.ty), Ty::Slice(_)) && rest.is_none()
                    || prefix
                        .iter()
                        .chain(suffix.iter())
                        .any(|p| self.refutable(p))
            }
            PatKind::Or(ps) => ps.iter().all(|p| self.refutable(p)),
        }
    }
}

/// What a value path names.
#[derive(Clone, Debug)]
pub(crate) enum ValueTarget {
    Res(Res),
    /// `Self` as a constructor.
    SelfCtor(Ty),
    /// Associated fn / const of a type.
    Assoc(Ty, DefId),
    /// `Trait::item` without a known `Self`.
    TraitItem(DefId, String),
    /// `Vec::new`, `Option::..` style built-in associated functions.
    LangAssoc(Ty, String),
    /// Catalog constant or associated function of an extern type.
    ExternCall(Ty, &'static str, u16, mirui_schema::api::CallableRef),
    /// Variant of a catalog enum.
    ExternVariant(Ty, u32),
}

pub(crate) fn is_fixed(x: &ExternTy) -> bool {
    x.namespace == "mirui" && x.desc.name == "Fixed"
}

fn wrap_to(v: i128, ty: &Ty) -> i128 {
    match ty {
        Ty::Int(k) => {
            let bits = k.bits();
            let m = v & ((1i128 << bits) - 1);
            if k.signed() && m >= (1i128 << (bits - 1)) {
                m - (1i128 << bits)
            } else {
                m
            }
        }
        _ => v,
    }
}

fn is_block_like(e: &syn::Expr) -> bool {
    matches!(
        e,
        syn::Expr::If(_)
            | syn::Expr::Match(_)
            | syn::Expr::Loop(_)
            | syn::Expr::While(_)
            | syn::Expr::ForLoop(_)
            | syn::Expr::Block(_)
            | syn::Expr::Unsafe(_)
    )
}

/// The conditions of a `let` chain, `a && let P = e && b`, in order: `None`
/// for a condition without a `let`.
fn let_chain(e: &syn::Expr) -> Option<Vec<&syn::Expr>> {
    fn flatten<'e>(e: &'e syn::Expr, out: &mut Vec<&'e syn::Expr>) {
        match e {
            syn::Expr::Binary(b) if matches!(b.op, syn::BinOp::And(_)) => {
                flatten(&b.left, out);
                flatten(&b.right, out);
            }
            other => out.push(other),
        }
    }
    let mut conds = Vec::new();
    flatten(e, &mut conds);
    (conds.len() > 1 && conds.iter().any(|c| matches!(c, syn::Expr::Let(_)))).then_some(conds)
}

/// `inner` under `conds`, each a nested `if` or `if let`.
fn nest_conditions(
    conds: &[&syn::Expr],
    inner: proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
    conds.iter().rev().fold(inner, |acc, cond| match cond {
        syn::Expr::Let(l) => {
            let (pat, expr) = (&l.pat, &l.expr);
            quote::quote_spanned!(l.let_token.span=> if let #pat = #expr { #acc })
        }
        cond => quote::quote!(if #cond { #acc }),
    })
}

fn contains_let(e: &syn::Expr) -> bool {
    match e {
        syn::Expr::Let(_) => true,
        syn::Expr::Binary(b) => contains_let(&b.left) || contains_let(&b.right),
        syn::Expr::Paren(p) => contains_let(&p.expr),
        _ => false,
    }
}

fn peel_paren(e: &syn::Expr) -> &syn::Expr {
    match e {
        syn::Expr::Paren(p) => peel_paren(&p.expr),
        syn::Expr::Group(g) => peel_paren(&g.expr),
        other => other,
    }
}

/// The described component a query row expression names.
/// `*{ let row = ..; C's row }`, the row a native call lends, split into
/// the block's statements and the row it reads; any other base as is.
fn lent_row_parts(base: Expr) -> (Option<Vec<Stmt>>, Expr) {
    let Expr { kind, ty, span } = base;
    let ExprKind::Deref(inner) = kind else {
        return (None, Expr { kind, ty, span });
    };
    match *inner {
        Expr {
            kind:
                ExprKind::Block(Block {
                    stmts,
                    tail: Some(row),
                }),
            ..
        } if matches!(
            row.kind,
            ExprKind::ComponentRow {
                comp: CompRef::Native(_),
                ..
            }
        ) =>
        {
            (Some(stmts), mk(ExprKind::Deref(row), ty, span))
        }
        inner => (None, mk(ExprKind::Deref(Box::new(inner)), ty, span)),
    }
}

pub(crate) fn native_row(e: &Expr) -> Option<NativeComp> {
    match &e.kind {
        ExprKind::ComponentRow {
            comp: CompRef::Native(c),
            ..
        } => Some(*c),
        ExprKind::Deref(x) => native_row(x),
        _ => None,
    }
}

/// Whether `e` evaluates to a component row (a query / `component!()` / helper
/// row alias, a lent-row block such as `ctx.style()`, a reborrow `&*row` /
/// `&mut *row`, or an auto-deref'd reference `&row` / `&mut row`).
fn is_row_arg(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::ComponentRow { .. } => true,
        ExprKind::Block(Block {
            tail: Some(tail), ..
        }) => is_row_arg(tail),
        ExprKind::Ref(_, inner) => match &inner.kind {
            ExprKind::Deref(inner) => is_row_arg(inner),
            _ => false,
        },
        ExprKind::Deref(inner) => match &inner.kind {
            ExprKind::Ref(_, inner) => is_row_arg(inner),
            _ => false,
        },
        _ => false,
    }
}

/// Replace the leaf [`ExprKind::ComponentRow`] inside `e` with
/// `ExprKind::Local(entity)` of type `entity_ty`, preserving any surrounding
/// block statements (such as the entity binding of `ctx.style()`).
fn rewrite_row_to_entity(e: Expr, entity_ty: &Ty) -> Option<(CompRef, Expr)> {
    let span = e.span;
    match e.kind {
        ExprKind::ComponentRow { entity, comp } => {
            Some((comp, mk(ExprKind::Local(entity), entity_ty.clone(), span)))
        }
        ExprKind::Block(Block {
            stmts,
            tail: Some(tail),
        }) => {
            let (comp, entity_expr) = rewrite_row_to_entity(*tail, entity_ty)?;
            Some((
                comp,
                mk(
                    ExprKind::Block(Block {
                        stmts,
                        tail: Some(Box::new(entity_expr)),
                    }),
                    entity_ty.clone(),
                    span,
                ),
            ))
        }
        ExprKind::Ref(_, inner) => match inner.kind {
            ExprKind::Deref(inner) => rewrite_row_to_entity(*inner, entity_ty),
            _ => None,
        },
        ExprKind::Deref(inner) => match inner.kind {
            ExprKind::Ref(_, inner) => rewrite_row_to_entity(*inner, entity_ty),
            _ => None,
        },
        _ => None,
    }
}
