//! Closure literals passed to a native closure parameter
//! ([`TyRef::Closure`], such as the `f` of `Signal::with(f)`).
//!
//! The native function calls the closure back while it runs and never keeps
//! it, so the closure borrows what it captures from the caller's frame. Its
//! body is checked in the enclosing function (captured locals resolve as
//! usual) and then lifted into a function of its own, `(env, args..) -> R`:
//!
//! - `env` is a reference to a tuple local of the caller holding a reference
//!   to every captured local (`&mut` when the closure mutates it, `&`
//!   otherwise), or the captured values themselves for a `move` closure; an
//!   `i32` zero when nothing is captured;
//! - a captured local `x` becomes `*(*env).k` (`(*env).k` for `move`).
//!
//! The argument passed to the native function is the pair
//! `(fn pointer, env)`: the two slots of a VM callable. As in Rust, the
//! receiver and the other arguments of the call must not use a captured
//! place in a conflicting way while the closure borrows it.

use mirui_schema::api::{FnDesc, Receiver, TyRef};

use super::expr::{FnCx, err_expr, mk};
use crate::diag::{Span, codes};
use crate::thir::*;

/// A lifted closure body, registered as a function when the enclosing body
/// is finished (its types are resolved with the enclosing body's).
pub(crate) struct PendingClosure {
    id: FnId,
    params: Vec<Ty>,
    ret: Ty,
    body: Body,
    model: Option<crate::hir::DefId>,
}

/// A lifted closure in its caller: statements storing its environment, its
/// function pointer, and `&env` (an `i32` zero when nothing is captured).
struct Lifted {
    stmts: Vec<Stmt>,
    fn_ptr: Expr,
    env: Expr,
    /// For a `move` closure with captures, the environment itself.
    env_value: Option<Expr>,
    captures: Vec<PlaceUse>,
}

impl Lifted {
    /// The closure as one value built from `[fn pointer, env]`.
    fn wrap(self, build: impl FnOnce(Vec<Expr>) -> ExprKind, ty: Ty, span: Span) -> Expr {
        let value = mk(build(vec![self.fn_ptr, self.env]), ty.clone(), span);
        if self.stmts.is_empty() {
            return value;
        }
        mk(
            ExprKind::Block(Block {
                stmts: self.stmts,
                tail: Some(Box::new(value)),
            }),
            ty,
            span,
        )
    }
}

/// One projection of a place path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Proj {
    Field(u32),
    Deref,
}

/// A place the closure or the call uses: its root local, its path and
/// whether the use is mutable.
#[derive(Clone, Debug)]
struct PlaceUse {
    local: LocalId,
    path: Vec<Proj>,
    mutable: bool,
    span: Span,
}

/// The method type parameter of a native call and the places its closure
/// argument borrows.
#[derive(Default)]
pub(crate) struct NativeClosures {
    generic: Option<Ty>,
    captures: Vec<PlaceUse>,
    /// One variable per erased type parameter, fixed by this call.
    pub(crate) erased: Vec<Ty>,
}

fn has_generic(t: &TyRef) -> bool {
    match t {
        TyRef::Generic(_) => true,
        TyRef::Closure(args, ret) => args.iter().any(has_generic) || has_generic(ret),
        _ => false,
    }
}

impl FnCx<'_, '_> {
    /// Start a native call: a fresh variable for the method's type
    /// parameter when its signature has one.
    pub(crate) fn native_closures(&mut self, desc: &FnDesc) -> NativeClosures {
        let generic = (desc.params.iter().any(|p| has_generic(&p.ty)) || has_generic(&desc.ret))
            .then(|| self.vars.general());
        let erased = desc.erased.iter().map(|_| self.vars.general()).collect();
        NativeClosures {
            generic,
            captures: Vec::new(),
            erased,
        }
    }

    /// The type of a described parameter or result, with the method's type
    /// parameter fixed by this call.
    pub(crate) fn native_ty(&mut self, closures: &NativeClosures, t: &TyRef, span: Span) -> Ty {
        match (t, &closures.generic) {
            (TyRef::Generic(_), Some(g)) => g.clone(),
            _ => {
                let outer = core::mem::replace(&mut self.cx.erased_args, closures.erased.clone());
                let ty = self.cx.ty_from_ref(t, span);
                self.cx.erased_args = outer;
                ty
            }
        }
    }

    /// The argument for a closure parameter, or `None` when `ty` is not one.
    pub(crate) fn native_closure_arg(
        &mut self,
        closures: &mut NativeClosures,
        arg: &syn::Expr,
        ty: &TyRef,
        span: Span,
    ) -> Option<Expr> {
        let TyRef::Closure(args, ret) = ty else {
            return None;
        };
        let mut arg = arg;
        while let syn::Expr::Paren(p) = arg {
            arg = &p.expr;
        }
        let syn::Expr::Closure(c) = arg else {
            self.error(
                codes::ESCAPING_CLOSURE,
                span,
                "this parameter takes a closure literal, `|..| ..`",
            );
            return Some(err_expr(span));
        };
        let span = self.span(c);
        if c.asyncness.is_some() || c.constness.is_some() || c.movability.is_some() {
            self.error(
                codes::UNSUPPORTED_EXPR,
                span,
                "only plain closures can be passed to native functions",
            );
            return Some(err_expr(span));
        }
        if c.inputs.len() != args.len() {
            self.error(
                codes::WRONG_ARG_COUNT,
                span,
                format!(
                    "this closure takes {} argument(s) but the function passes {}",
                    c.inputs.len(),
                    args.len()
                ),
            );
            return Some(err_expr(span));
        }
        let arg_tys: Vec<Ty> = args
            .iter()
            .map(|t| self.native_ty(closures, t, span))
            .collect();
        let ret = self.native_ty(closures, ret, span);
        if let syn::ReturnType::Type(_, t) = &c.output {
            let declared = self.lower_ty(t);
            if !self.vars.unify(&declared, &ret) {
                self.mismatch(self.span(t), &ret, &declared);
            }
        }
        let lifted = self.lift_closure(c, &arg_tys, ret, true, true, None);
        closures.captures.extend(lifted.captures.iter().cloned());
        let pair_ty = Ty::Tuple(vec![lifted.fn_ptr.ty.clone(), lifted.env.ty.clone()]);
        Some(lifted.wrap(ExprKind::Tuple, pair_ty, span))
    }

    /// Check the body of closure literal `c` in the enclosing function, with
    /// parameters of `arg_tys` and result `ret`, and lift it into a function
    /// taking its environment first. `native`: the arguments come from a
    /// native function, which passes a `&T` argument as a copy of the value.
    fn lift_closure(
        &mut self,
        c: &syn::ExprClosure,
        arg_tys: &[Ty],
        ret: Ty,
        native: bool,
        env: bool,
        model: Option<crate::hir::DefId>,
    ) -> Lifted {
        let span = self.span(c);
        let move_captures = c.capture.is_some();

        // Check the body in the enclosing function, with its own return
        // type, labels and parameters.
        let start = self.locals.len() as u32;
        let saved_ret = std::mem::replace(&mut self.ret_ty, ret.clone());
        let saved_labels = std::mem::take(&mut self.labels);
        self.scopes.push(Vec::new());
        let mut params = Vec::new();
        let mut prologue = Vec::new();
        // The native side passes a `&T` argument as a copy of the value; the
        // closure's parameter borrows that copy.
        let mut wire_tys = Vec::new();
        for (input, ty) in c.inputs.iter().zip(arg_tys) {
            let pspan = self.span(input);
            let by_ref = match self.shallow(ty) {
                Ty::Ref(false, inner) if native && !matches!(*inner, Ty::Str | Ty::Slice(_)) => {
                    Some(*inner)
                }
                _ => None,
            };
            if let Some(inner) = by_ref {
                let copy = self.new_local("<arg>", inner.clone(), false, pspan);
                params.push(copy);
                wire_tys.push(inner.clone());
                let copy = mk(ExprKind::Local(copy), inner, pspan);
                let init = mk(ExprKind::Ref(false, Box::new(copy)), ty.clone(), pspan);
                let pat = self.pat(input, ty);
                self.check_irrefutable(&pat);
                prologue.push(Stmt::Let {
                    pat,
                    init: Some(init),
                    otherwise: None,
                    span: pspan,
                });
                continue;
            }
            wire_tys.push(ty.clone());
            if let syn::Pat::Ident(pi) = input
                && pi.subpat.is_none()
                && pi.by_ref.is_none()
            {
                let name = pi.ident.to_string();
                let id = self.new_local(&name, ty.clone(), pi.mutability.is_some(), pspan);
                self.bind_name(&name, id);
                params.push(id);
            } else {
                let id = self.new_local("<param>", ty.clone(), false, pspan);
                params.push(id);
                let init = mk(ExprKind::Local(id), ty.clone(), pspan);
                let pat = self.pat(input, ty);
                self.check_irrefutable(&pat);
                prologue.push(Stmt::Let {
                    pat,
                    init: Some(init),
                    otherwise: None,
                    span: pspan,
                });
            }
        }
        let body = self.expr(&c.body, Some(&ret));
        let mut body = self.coerce(body, &ret);
        self.scopes.pop();
        self.labels = saved_labels;
        self.ret_ty = saved_ret;
        if !prologue.is_empty() {
            let (bspan, bty) = (body.span, body.ty.clone());
            body = mk(
                ExprKind::Block(Block {
                    stmts: prologue,
                    tail: Some(Box::new(body)),
                }),
                bty,
                bspan,
            );
        }
        let end = self.locals.len() as u32;

        // What the body uses of the enclosing function.
        let mut uses = Vec::new();
        place_uses(&body, false, &mut uses);
        uses.retain(|u| u.local.0 < start);
        let mut captured: Vec<(LocalId, bool)> = Vec::new();
        for u in &uses {
            // Writing through a reference the local holds leaves the local
            // itself unchanged.
            let mutates = u.mutable && !u.path.contains(&Proj::Deref);
            match captured.iter_mut().find(|(l, _)| *l == u.local) {
                Some((_, m)) => *m |= mutates,
                None => captured.push((u.local, mutates)),
            }
        }
        let captures: Vec<PlaceUse> = uses
            .iter()
            .cloned()
            .map(|mut u| {
                // A `move` closure copies the values in before the call.
                if move_captures {
                    u.mutable = false;
                }
                u
            })
            .collect();

        // The environment.
        let env_mut = captured.iter().any(|(_, m)| *m);
        let fields: Vec<Ty> = captured
            .iter()
            .map(|(l, m)| {
                let t = self.locals[l.0 as usize].ty.clone();
                if move_captures {
                    t
                } else {
                    Ty::Ref(*m, Box::new(t))
                }
            })
            .collect();
        let (env_ty, env_param_ty) = if captured.is_empty() {
            (Ty::Int(IntTy::I32), Ty::Int(IntTy::I32))
        } else {
            let tuple = Ty::Tuple(fields.clone());
            (tuple.clone(), Ty::Ref(env_mut, Box::new(tuple)))
        };

        // Lift the body: the closure's locals follow the environment.
        let mut locals = vec![LocalDecl {
            name: "<env>".to_string(),
            ty: env_param_ty.clone(),
            mutable: false,
            span,
        }];
        locals.extend(self.locals[start as usize..end as usize].iter().cloned());
        let remap = Remap {
            start,
            end,
            env_ty: env_param_ty.clone(),
            captured: &captured,
            fields: &fields,
            move_captures,
        };
        remap.expr(&mut body);
        // Without captures and without `env`, a plain function (a closure
        // coerced to a `fn` pointer); its unused environment local stays.
        let with_env = env || !captured.is_empty();
        let (lifted_params, fn_params) = if model.is_some() {
            // A lifted `model.update` transaction takes `self: &mut Model` as
            // parameter 0 (so codegen recognises `model_receiver` and emits
            // `ModelCommit`), followed by the environment when it captures.
            let mut lp: Vec<LocalId> = params.iter().map(|p| LocalId(1 + p.0 - start)).collect();
            let mut fp = wire_tys;
            if !captured.is_empty() {
                lp.push(LocalId(0));
                fp.push(env_param_ty.clone());
            }
            (lp, fp)
        } else {
            let lp: Vec<LocalId> = with_env
                .then_some(LocalId(0))
                .into_iter()
                .chain(params.iter().map(|p| LocalId(1 + p.0 - start)))
                .collect();
            let mut fp = if with_env {
                vec![env_param_ty.clone()]
            } else {
                Vec::new()
            };
            fp.extend(wire_tys);
            (lp, fp)
        };
        let id = self.cx.reserve_closure_fn();
        self.closures.push(PendingClosure {
            id,
            params: fn_params.clone(),
            ret: ret.clone(),
            body: Body {
                params: lifted_params,
                locals,
                value: body,
            },
            model,
        });

        // The function pointer and `&env` in the caller.
        let fn_ty = Ty::FnPtr(fn_params, Box::new(ret));
        let fn_ptr = mk(ExprKind::FnPtr(id), fn_ty, span);
        if captured.is_empty() {
            let zero = mk(ExprKind::Lit(Lit::Int(0)), env_ty, span);
            return Lifted {
                stmts: Vec::new(),
                fn_ptr,
                env: zero,
                env_value: None,
                captures,
            };
        }
        let values = captured
            .iter()
            .zip(&fields)
            .map(|((l, m), t)| {
                let local = mk(
                    ExprKind::Local(*l),
                    self.locals[l.0 as usize].ty.clone(),
                    span,
                );
                if move_captures {
                    local
                } else {
                    mk(ExprKind::Ref(*m, Box::new(local)), t.clone(), span)
                }
            })
            .collect();
        let env = self.new_local("<closure env>", env_ty.clone(), env_mut, span);
        let pat = Pat {
            kind: PatKind::Binding {
                local: env,
                by_ref: None,
                sub: None,
            },
            ty: env_ty.clone(),
            span,
        };
        let init = mk(ExprKind::Tuple(values), env_ty.clone(), span);
        let env_value = move_captures.then(|| init.clone());
        let env_ref = mk(
            ExprKind::Ref(env_mut, Box::new(mk(ExprKind::Local(env), env_ty, span))),
            env_param_ty,
            span,
        );
        Lifted {
            stmts: vec![Stmt::Let {
                pat,
                init: Some(init),
                otherwise: None,
                span,
            }],
            fn_ptr,
            env: env_ref,
            env_value,
            captures,
        }
    }

    /// Reject a call whose receiver or arguments use a place its closure
    /// borrows in a conflicting way (one of the two uses is mutable), as
    /// Rust does. `args` are the lowered arguments, receiver first.
    pub(crate) fn check_closure_borrows(
        &mut self,
        closures: &NativeClosures,
        desc: &FnDesc,
        args: &[Expr],
    ) {
        if closures.captures.is_empty() {
            return;
        }
        let mut call_uses = Vec::new();
        let receiver = usize::from(desc.receiver != Receiver::None);
        for (i, a) in args.iter().enumerate() {
            let mutable = match (&a.kind, i < receiver) {
                (ExprKind::Ref(m, _), _) => *m,
                (_, true) => desc.receiver == Receiver::RefMut,
                _ => continue,
            };
            if let ExprKind::Ref(_, place) = &a.kind
                && let Some((local, path)) = place_path(place)
            {
                call_uses.push(PlaceUse {
                    local,
                    path,
                    mutable,
                    span: a.span,
                });
            }
        }
        for u in &call_uses {
            let Some(c) = closures.captures.iter().find(|c| {
                c.local == u.local && (c.mutable || u.mutable) && overlaps(&c.path, &u.path)
            }) else {
                continue;
            };
            let name = self.locals[u.local.0 as usize].name.clone();
            let message = match (u.mutable, c.mutable) {
                (true, true) => format!(
                    "cannot borrow `{name}` mutably for this call: its closure also borrows it mutably"
                ),
                (true, false) => format!(
                    "cannot borrow `{name}` mutably for this call: its closure also borrows it"
                ),
                _ => {
                    format!("cannot borrow `{name}` for this call: its closure borrows it mutably")
                }
            };
            self.error(codes::CLOSURE_BORROW, c.span, message);
            return;
        }
    }

    /// Register the closures lifted from this body, now that its types are
    /// resolved.
    pub(crate) fn finish_closures(&mut self, reported: &mut std::collections::BTreeSet<Span>) {
        for mut c in std::mem::take(&mut self.closures) {
            self.zonk_expr(&mut c.body.value, reported);
            self.check_matches(&c.body.value);
            let mut unresolved = false;
            for l in &mut c.body.locals {
                l.ty = self.vars.resolve(&l.ty, &mut unresolved);
            }
            let params = c
                .params
                .iter()
                .map(|t| self.vars.resolve(t, &mut unresolved))
                .collect();
            let ret = self.vars.resolve(&c.ret, &mut unresolved);
            let name = format!("{{closure#{}}}", c.id.0);
            self.cx.define_closure_fn(
                c.id,
                FnDef {
                    def: self.module,
                    self_ty: None,
                    prelude: false,
                    name,
                    params,
                    ret,
                    body: c.body,
                    is_const: false,
                    model: c.model,
                    public: false,
                    system: false,
                    compose: false,
                },
            );
        }
    }
}

impl super::Cx<'_> {
    /// An id for a lifted closure, defined by [`Self::define_closure_fn`].
    fn reserve_closure_fn(&mut self) -> FnId {
        let id = FnId(self.fns.len() as u32);
        self.fns.push(None);
        // Never looked up: the id is not queued or keyed by an instance.
        self.instance_keys
            .push((self.krate.root, None, Vec::new(), Vec::new()));
        id
    }

    fn define_closure_fn(&mut self, id: FnId, def: FnDef) {
        if let Some(slot) = self.fns.get_mut(id.0 as usize) {
            *slot = Some(def);
        }
    }
}

/// Whether one path is a prefix of the other: the places overlap.
pub(super) fn overlaps(a: &[Proj], b: &[Proj]) -> bool {
    a.iter().zip(b).all(|(x, y)| x == y)
}

/// The root local and path of a place expression; an index covers the
/// whole indexed place.
pub(super) fn place_path(e: &Expr) -> Option<(LocalId, Vec<Proj>)> {
    match &e.kind {
        ExprKind::Local(l) => Some((*l, Vec::new())),
        ExprKind::Field(base, n) => {
            let (l, mut p) = place_path(base)?;
            p.push(Proj::Field(*n));
            Some((l, p))
        }
        ExprKind::Deref(base) => {
            let (l, mut p) = place_path(base)?;
            p.push(Proj::Deref);
            Some((l, p))
        }
        ExprKind::Index(base, _) => place_path(base),
        _ => None,
    }
}

/// The index operands along a place expression.
fn index_operands<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match &e.kind {
        ExprKind::Field(base, _) | ExprKind::Deref(base) => index_operands(base, out),
        ExprKind::Index(base, i) => {
            out.push(i);
            index_operands(base, out);
        }
        _ => {}
    }
}

fn pat_binds_mut_ref(p: &Pat) -> bool {
    let mut found = false;
    each_pat(p, &mut |q| {
        if let PatKind::Binding {
            by_ref: Some(true), ..
        } = q.kind
        {
            found = true;
        }
    });
    found
}

fn each_pat(p: &Pat, f: &mut impl FnMut(&Pat)) {
    f(p);
    match &p.kind {
        PatKind::Binding { sub: Some(s), .. } => each_pat(s, f),
        PatKind::Tuple(ps) | PatKind::Or(ps) => ps.iter().for_each(|q| each_pat(q, f)),
        PatKind::Adt { fields, .. } => fields.iter().for_each(|(_, q)| each_pat(q, f)),
        PatKind::LangVariant { value: Some(v), .. } | PatKind::Deref(v) => each_pat(v, f),
        PatKind::Slice {
            prefix,
            rest,
            suffix,
        } => {
            prefix.iter().chain(suffix).for_each(|q| each_pat(q, f));
            if let Some(r) = rest {
                each_pat(r, f);
            }
        }
        _ => {}
    }
}

/// Every place `e` uses, mutable when it is assigned, borrowed mutably or
/// matched with a `ref mut` binding.
fn place_uses(e: &Expr, mutable: bool, out: &mut Vec<PlaceUse>) {
    if let Some((local, path)) = place_path(e) {
        out.push(PlaceUse {
            local,
            path,
            mutable,
            span: e.span,
        });
        let mut operands = Vec::new();
        index_operands(e, &mut operands);
        for i in operands {
            place_uses(i, false, out);
        }
        return;
    }
    match &e.kind {
        ExprKind::Assign(l, r) | ExprKind::AssignOp(_, l, r) => {
            place_uses(l, true, out);
            place_uses(r, false, out);
        }
        ExprKind::Ref(m, p) => place_uses(p, *m, out),
        ExprKind::Match { scrutinee, arms } => {
            let m = arms.iter().any(|a| pat_binds_mut_ref(&a.pat));
            place_uses(scrutinee, m, out);
            for a in arms {
                if let Some(g) = &a.guard {
                    place_uses(g, false, out);
                }
                place_uses(&a.body, false, out);
            }
        }
        ExprKind::Block(b) => {
            for s in &b.stmts {
                match s {
                    Stmt::Let {
                        pat,
                        init,
                        otherwise,
                        ..
                    } => {
                        if let Some(i) = init {
                            place_uses(i, pat_binds_mut_ref(pat), out);
                        }
                        if let Some(o) = otherwise {
                            place_uses(o, false, out);
                        }
                    }
                    Stmt::Expr(x) => place_uses(x, false, out),
                }
            }
            if let Some(t) = &b.tail {
                place_uses(t, false, out);
            }
        }
        _ => each_child(e, &mut |c| place_uses(c, false, out)),
    }
}

/// The direct subexpressions of `e` other than those of a block or match.
fn each_child(e: &Expr, f: &mut impl FnMut(&Expr)) {
    match &e.kind {
        ExprKind::Unary(_, a)
        | ExprKind::Cast(a)
        | ExprKind::Field(a, _)
        | ExprKind::Deref(a)
        | ExprKind::Ref(_, a)
        | ExprKind::Unsize(a)
        | ExprKind::Repeat(a, _)
        | ExprKind::VariantIndex(a)
        | ExprKind::Len(a)
        | ExprKind::Loop { body: a, .. }
        | ExprKind::Query { body: a, .. } => f(a),
        ExprKind::Ui(tree) => tree.exprs().into_iter().for_each(f),
        ExprKind::Binary(_, a, b)
        | ExprKind::Logic(_, a, b)
        | ExprKind::Assign(a, b)
        | ExprKind::AssignOp(_, a, b)
        | ExprKind::Index(a, b)
        | ExprKind::VecRepeat(a, b) => {
            f(a);
            f(b);
        }
        ExprKind::Call { callee, args } => {
            if let Callee::Indirect(c) = callee {
                f(c);
            }
            args.iter().for_each(f);
        }
        ExprKind::SubSlice {
            base, start, end, ..
        } => {
            f(base);
            for x in [start, end].into_iter().flatten() {
                f(x);
            }
        }
        ExprKind::Adt { fields: xs, .. }
        | ExprKind::Tuple(xs)
        | ExprKind::Command { args: xs, .. }
        | ExprKind::Array(xs)
        | ExprKind::VecLit(xs) => xs.iter().for_each(f),
        ExprKind::LangVariant { value: v, .. }
        | ExprKind::Break { value: v, .. }
        | ExprKind::Return(v)
        | ExprKind::Trap(_, v) => {
            if let Some(v) = v {
                f(v);
            }
        }
        ExprKind::If {
            cond,
            then,
            otherwise,
        } => {
            f(cond);
            f(then);
            if let Some(o) = otherwise {
                f(o);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            f(scrutinee);
            for a in arms {
                if let Some(g) = &a.guard {
                    f(g);
                }
                f(&a.body);
            }
        }
        ExprKind::Block(b) => {
            for s in &b.stmts {
                match s {
                    Stmt::Let {
                        init, otherwise, ..
                    } => {
                        if let Some(i) = init {
                            f(i);
                        }
                        if let Some(o) = otherwise {
                            f(o);
                        }
                    }
                    Stmt::Expr(x) => f(x),
                }
            }
            if let Some(t) = &b.tail {
                f(t);
            }
        }
        ExprKind::Lit(_)
        | ExprKind::Local(_)
        | ExprKind::Const(_)
        | ExprKind::Static(_)
        | ExprKind::FnPtr(_)
        | ExprKind::Continue(_)
        | ExprKind::ComponentRow { .. }
        | ExprKind::HasComponent { .. }
        | ExprKind::ResourceRow { .. }
        | ExprKind::ModuleEvent(_)
        | ExprKind::ModelHandle(_)
        | ExprKind::Error => {}
    }
}

/// Rewrites a closure body into the lifted function's locals.
struct Remap<'a> {
    start: u32,
    end: u32,
    env_ty: Ty,
    captured: &'a [(LocalId, bool)],
    fields: &'a [Ty],
    move_captures: bool,
}

impl Remap<'_> {
    fn local(&self, l: LocalId) -> LocalId {
        debug_assert!(l.0 >= self.start && l.0 < self.end);
        LocalId(1 + l.0 - self.start)
    }

    fn pat(&self, p: &mut Pat) {
        if let PatKind::Binding { local, .. } = &mut p.kind {
            *local = self.local(*local);
        }
        match &mut p.kind {
            PatKind::Binding { sub: Some(s), .. } => self.pat(s),
            PatKind::Tuple(ps) | PatKind::Or(ps) => ps.iter_mut().for_each(|q| self.pat(q)),
            PatKind::Adt { fields, .. } => fields.iter_mut().for_each(|(_, q)| self.pat(q)),
            PatKind::LangVariant { value: Some(v), .. } | PatKind::Deref(v) => self.pat(v),
            PatKind::Slice {
                prefix,
                rest,
                suffix,
            } => {
                prefix.iter_mut().chain(suffix).for_each(|q| self.pat(q));
                if let Some(r) = rest {
                    self.pat(r);
                }
            }
            _ => {}
        }
    }

    fn expr(&self, e: &mut Expr) {
        if let ExprKind::Local(l) = e.kind {
            if l.0 >= self.start {
                e.kind = ExprKind::Local(self.local(l));
                return;
            }
            let k = self
                .captured
                .iter()
                .position(|(c, _)| *c == l)
                .expect("captured local");
            let span = e.span;
            let env = mk(ExprKind::Local(LocalId(0)), self.env_ty.clone(), span);
            let field_ty = self.fields[k].clone();
            let tuple_ty = match &self.env_ty {
                Ty::Ref(_, t) => (**t).clone(),
                t => t.clone(),
            };
            let tuple = mk(ExprKind::Deref(Box::new(env)), tuple_ty, span);
            let field = mk(ExprKind::Field(Box::new(tuple), k as u32), field_ty, span);
            e.kind = if self.move_captures {
                field.kind
            } else {
                ExprKind::Deref(Box::new(field))
            };
            return;
        }
        match &mut e.kind {
            ExprKind::Block(b) => {
                for s in &mut b.stmts {
                    match s {
                        Stmt::Let {
                            pat,
                            init,
                            otherwise,
                            ..
                        } => {
                            self.pat(pat);
                            if let Some(i) = init {
                                self.expr(i);
                            }
                            if let Some(o) = otherwise {
                                self.expr(o);
                            }
                        }
                        Stmt::Expr(x) => self.expr(x),
                    }
                }
                if let Some(t) = &mut b.tail {
                    self.expr(t);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for a in arms {
                    self.pat(&mut a.pat);
                    if let Some(g) = &mut a.guard {
                        self.expr(g);
                    }
                    self.expr(&mut a.body);
                }
            }
            _ => each_child_mut(e, &mut |c| self.expr(c)),
        }
    }
}

/// [`each_child`] for rewriting (blocks and matches are handled by the
/// caller, which also visits their patterns).
fn each_child_mut(e: &mut Expr, f: &mut impl FnMut(&mut Expr)) {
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
        | ExprKind::Loop { body: a, .. }
        | ExprKind::Query { body: a, .. } => f(a),
        ExprKind::Ui(tree) => tree.exprs_mut().into_iter().for_each(f),
        ExprKind::Binary(_, a, b)
        | ExprKind::Logic(_, a, b)
        | ExprKind::Assign(a, b)
        | ExprKind::AssignOp(_, a, b)
        | ExprKind::Index(a, b)
        | ExprKind::VecRepeat(a, b) => {
            f(a);
            f(b);
        }
        ExprKind::Call { callee, args } => {
            if let Callee::Indirect(c) = callee {
                f(c);
            }
            args.iter_mut().for_each(f);
        }
        ExprKind::SubSlice {
            base, start, end, ..
        } => {
            f(base);
            for x in [start, end].into_iter().flatten() {
                f(x);
            }
        }
        ExprKind::Adt { fields: xs, .. }
        | ExprKind::Tuple(xs)
        | ExprKind::Command { args: xs, .. }
        | ExprKind::Array(xs)
        | ExprKind::VecLit(xs) => xs.iter_mut().for_each(f),
        ExprKind::LangVariant { value: v, .. }
        | ExprKind::Break { value: v, .. }
        | ExprKind::Return(v)
        | ExprKind::Trap(_, v) => {
            if let Some(v) = v {
                f(v);
            }
        }
        ExprKind::If {
            cond,
            then,
            otherwise,
        } => {
            f(cond);
            f(then);
            if let Some(o) = otherwise {
                f(o);
            }
        }
        ExprKind::Match { .. } | ExprKind::Block(_) => {
            unreachable!("handled by the caller")
        }
        ExprKind::Lit(_)
        | ExprKind::Local(_)
        | ExprKind::Const(_)
        | ExprKind::Static(_)
        | ExprKind::FnPtr(_)
        | ExprKind::Continue(_)
        | ExprKind::ComponentRow { .. }
        | ExprKind::HasComponent { .. }
        | ExprKind::ResourceRow { .. }
        | ExprKind::ModuleEvent(_)
        | ExprKind::ModelHandle(_)
        | ExprKind::Error => {}
    }
}

// ---------------------------------------------------------------- values

impl super::Cx<'_> {
    /// The prelude struct holding a closure value ([`FnCx::closure_value`]).
    pub(crate) fn closure_struct(&self) -> Option<crate::hir::DefId> {
        self.prelude_items().into_iter().find(|&d| {
            let def = self.krate.def(d);
            def.kind == crate::hir::DefKind::Struct && def.attrs.lang.as_deref() == Some("Closure")
        })
    }
}

impl FnCx<'_, '_> {
    /// The function pointer type and environment type of a closure value
    /// type, `__Closure<fn(&env, args..) -> R, &env>`.
    pub(crate) fn closure_parts(&mut self, ty: &Ty) -> Option<(Vec<Ty>, Ty)> {
        let cs = self.cx.closure_struct()?;
        let Ty::Generic(id, args) = self.shallow(ty) else {
            return None;
        };
        if id != cs {
            return None;
        }
        match args.first().map(|t| self.shallow(t)) {
            Some(Ty::FnPtr(ps, r)) => Some((ps, *r)),
            _ => None,
        }
    }

    /// The value type of a closure with parameters `args` and result `ret`,
    /// its environment left to inference.
    /// A closure type by its signature, `closure(i32) -> i32` (its
    /// environment may still be unknown).
    pub(crate) fn show_closure(&self, ty: &Ty) -> Option<String> {
        let Ty::Generic(cs, args) = ty else {
            return None;
        };
        if self.cx.closure_struct() != Some(*cs) {
            return None;
        }
        let Some(Ty::FnPtr(ps, r)) = args.first().map(|t| self.vars.shallow(t)) else {
            return None;
        };
        let shown: Vec<String> = ps.iter().skip(1).map(|t| self.show(t)).collect();
        Some(format!(
            "closure({}) -> {}",
            shown.join(", "),
            self.show(&r)
        ))
    }

    pub(crate) fn closure_ty(&mut self, args: Vec<Ty>, ret: Ty) -> Option<Ty> {
        let cs = self.cx.closure_struct()?;
        let mut ps = vec![self.vars.general()];
        ps.extend(args);
        let env = self.vars.general();
        Some(Ty::Generic(cs, vec![Ty::FnPtr(ps, Box::new(ret)), env]))
    }

    /// A closure literal used as a value: bound to a local, or passed to a
    /// generic function. Its parameter and result types come from
    /// `expected` when that is a closure type, else from inference.
    pub(crate) fn closure_value(&mut self, c: &syn::ExprClosure, expected: Option<&Ty>) -> Expr {
        let span = self.span(c);
        if c.asyncness.is_some() || c.constness.is_some() || c.movability.is_some() {
            self.error(
                codes::UNSUPPORTED_EXPR,
                span,
                "only plain closures are supported in dynamic modules",
            );
            return err_expr(span);
        }
        if let Some(t) = expected
            && let Ty::FnPtr(ps, r) = self.shallow(t)
        {
            return self.closure_fn_ptr(c, ps, *r, span);
        }
        let parts = expected.and_then(|t| self.closure_parts(t));
        let (arg_tys, ret) = match parts {
            Some((ps, r)) if ps.len() == c.inputs.len() + 1 => (ps[1..].to_vec(), r),
            Some((ps, _)) => {
                self.error(
                    codes::WRONG_ARG_COUNT,
                    span,
                    format!(
                        "closure is expected to take {} argument(s), but it takes {}",
                        ps.len() - 1,
                        c.inputs.len()
                    ),
                );
                return err_expr(span);
            }
            None => (
                c.inputs.iter().map(|_| self.vars.general()).collect(),
                self.vars.general(),
            ),
        };
        let ret = match &c.output {
            syn::ReturnType::Type(_, t) => {
                let declared = self.lower_ty(t);
                if !self.vars.unify(&declared, &ret) {
                    self.mismatch(self.span(t), &ret, &declared);
                }
                declared
            }
            syn::ReturnType::Default => ret,
        };
        let Some(cs) = self.cx.closure_struct() else {
            return err_expr(span);
        };
        // Built once, so its instances can be laid out.
        let _ = self.cx.adt(cs);
        let mut lifted = self.lift_closure(c, &arg_tys, ret, false, true, None);
        self.last_closure = Some((
            c.capture.is_some(),
            lifted.captures.iter().map(|p| p.local).collect(),
        ));
        // A `move` closure value owns its environment, so it can outlive
        // the scope it was made in (a closure pushed in a loop).
        if let Some(v) = lifted.env_value.take() {
            lifted.stmts.clear();
            lifted.env = v;
        }
        let ty = Ty::Generic(cs, vec![lifted.fn_ptr.ty.clone(), lifted.env.ty.clone()]);
        if let Some(t) = expected {
            self.vars.unify(t, &ty);
        }
        lifted.wrap(
            |fields| ExprKind::Adt {
                ty: ty.clone(),
                variant: 0,
                fields,
            },
            ty.clone(),
            span,
        )
    }

    /// A closure literal where a `fn` pointer is expected: as in Rust, only
    /// a closure that captures nothing.
    fn closure_fn_ptr(&mut self, c: &syn::ExprClosure, ps: Vec<Ty>, ret: Ty, span: Span) -> Expr {
        if ps.len() != c.inputs.len() {
            self.error(
                codes::WRONG_ARG_COUNT,
                span,
                format!(
                    "this closure takes {} argument(s) but the `fn` pointer type takes {}",
                    c.inputs.len(),
                    ps.len()
                ),
            );
            return err_expr(span);
        }
        let lifted = self.lift_closure(c, &ps, ret, false, false, None);
        if !lifted.captures.is_empty() {
            self.error(
                codes::TYPE_MISMATCH,
                span,
                "closures can only be coerced to `fn` types if they do not capture any variables",
            );
            return err_expr(span);
        }
        lifted.fn_ptr
    }

    /// `f(args)` on a closure value `f` (or a reference to one): its
    /// function called with its environment first. `None` when `f` is not
    /// a closure value.
    pub(crate) fn call_closure_value(
        &mut self,
        f: Expr,
        args: &[&syn::Expr],
        span: Span,
    ) -> Result<Expr, Box<Expr>> {
        let mut f = f;
        while let Ty::Ref(_, inner) = self.shallow(&f.ty) {
            f = mk(ExprKind::Deref(Box::new(f)), *inner, span);
        }
        let Some((ps, ret)) = self.closure_parts(&f.ty) else {
            return Err(Box::new(f));
        };
        if ps.len() != args.len() + 1 {
            self.error(
                codes::WRONG_ARG_COUNT,
                span,
                format!(
                    "this closure takes {} argument(s) but {} were supplied",
                    ps.len() - 1,
                    args.len()
                ),
            );
            return Ok(err_expr(span));
        }
        let Ty::Generic(_, targs) = self.shallow(&f.ty) else {
            return Err(Box::new(f));
        };
        let fn_ty = targs[0].clone();
        let env_ty = targs[1].clone();
        let env = mk(
            ExprKind::Field(Box::new(f.clone()), 1),
            env_ty.clone(),
            span,
        );
        // An owned environment (`move`) is passed by reference.
        let env = match self.shallow(&ps[0]) {
            Ty::Ref(m, _) if !matches!(self.shallow(&env_ty), Ty::Ref(..)) => {
                mk(ExprKind::Ref(m, Box::new(env)), ps[0].clone(), span)
            }
            _ => env,
        };
        let mut lowered = vec![env];
        for (a, t) in args.iter().zip(&ps[1..]) {
            lowered.push(self.expr_coerce(a, t));
        }
        let callee = mk(ExprKind::Field(Box::new(f), 0), fn_ty, span);
        Ok(mk(
            ExprKind::Call {
                callee: Callee::Indirect(Box::new(callee)),
                args: lowered,
            },
            ret,
            span,
        ))
    }

    /// Give each type parameter of `item` bounded by `Fn(A..) -> R` (or
    /// `FnMut` / `FnOnce`) the closure type of that signature, so a closure
    /// literal argument gets its parameter types from the bound.
    pub(crate) fn seed_fn_bounds(&mut self, item: crate::hir::DefId, gargs: &[Ty]) {
        let def = self.cx.def(item);
        let crate::hir::ItemNode::Fn { sig, .. } = &def.node else {
            return;
        };
        let params = self.cx.params_of(item);
        let mut found: Vec<(usize, &syn::ParenthesizedGenericArguments)> = Vec::new();
        fn scan<'s>(
            params: &[super::mono::GenericParam],
            name: &str,
            bounds: &'s syn::punctuated::Punctuated<syn::TypeParamBound, syn::Token![+]>,
            found: &mut Vec<(usize, &'s syn::ParenthesizedGenericArguments)>,
        ) {
            let Some(i) = params.iter().position(|p| p.name == name) else {
                return;
            };
            for b in bounds {
                if let syn::TypeParamBound::Trait(tb) = b
                    && let Some(seg) = tb.path.segments.last()
                    && matches!(seg.ident.to_string().as_str(), "Fn" | "FnMut" | "FnOnce")
                    && let syn::PathArguments::Parenthesized(p) = &seg.arguments
                {
                    found.push((i, p));
                }
            }
        }
        for p in sig.generics.type_params() {
            scan(&params, &p.ident.to_string(), &p.bounds, &mut found);
        }
        for w in sig.generics.where_clause.iter().flat_map(|w| &w.predicates) {
            if let syn::WherePredicate::Type(pt) = w
                && let syn::Type::Path(tp) = &pt.bounded_ty
                && let Some(id) = tp.path.get_ident()
            {
                scan(&params, &id.to_string(), &pt.bounds, &mut found);
            }
        }
        if found.is_empty() {
            return;
        }
        let (module, file) = (def.module, def.file);
        for (i, p) in found {
            let Some(var) = gargs.get(i) else {
                continue;
            };
            let (args, ret) = self.cx.with_generics(item, gargs, |cx| {
                let args: Vec<Ty> = p
                    .inputs
                    .iter()
                    .map(|t| cx.lower_ty(module, None, t, file, None))
                    .collect();
                let ret = match &p.output {
                    syn::ReturnType::Default => Ty::Unit,
                    syn::ReturnType::Type(_, t) => cx.lower_ty(module, None, t, file, None),
                };
                (args, ret)
            });
            if let Some(t) = self.closure_ty(args, ret) {
                let var = var.clone();
                self.vars.unify(&var, &t);
            }
        }
    }

    /// Lift a concrete described framework function or method used as a value
    /// (e.g. `let rgb = Color::rgb;`, `.map(Color::from_hex)`) into a
    /// zero-capture wrapper function returning a plain `fn(...) -> R` pointer.
    pub(super) fn native_fn_value(
        &mut self,
        owner: Option<&Ty>,
        namespace: &'static str,
        id: u16,
        item: mirui_schema::api::CallableRef,
        span: Span,
    ) -> Option<Expr> {
        if self.in_const {
            return None;
        }
        let desc = match item {
            mirui_schema::api::CallableRef::Fn { item, .. }
            | mirui_schema::api::CallableRef::Method { item, .. } => item,
            _ => return None,
        };
        if !desc.erased.is_empty() {
            return None;
        }
        fn is_concrete(tr: &TyRef) -> bool {
            match tr {
                TyRef::Closure(..)
                | TyRef::Generic(_)
                | TyRef::Param(_)
                | TyRef::Into(_)
                | TyRef::IntoIter(_) => false,
                TyRef::Option(t)
                | TyRef::Slice(t)
                | TyRef::Ref(t)
                | TyRef::RefMut(t)
                | TyRef::Vec(t)
                | TyRef::BoundedVec(t, _)
                | TyRef::Cow(t)
                | TyRef::Array(t, _) => is_concrete(t),
                TyRef::Result(a, b) => is_concrete(a) && is_concrete(b),
                TyRef::Tuple(ts) => ts.iter().all(is_concrete),
                TyRef::FnPtr(ps, r) => ps.iter().all(is_concrete) && is_concrete(r),
                _ => true,
            }
        }
        if !desc.params.iter().all(|p| is_concrete(&p.ty)) || !is_concrete(&desc.ret) {
            return None;
        }
        let mut param_tys = Vec::with_capacity(desc.params.len() + 1);
        match desc.receiver {
            Receiver::None => {}
            Receiver::Value => param_tys.push(owner?.clone()),
            Receiver::Ref => param_tys.push(Ty::Ref(false, Box::new(owner?.clone()))),
            Receiver::RefMut => param_tys.push(Ty::Ref(true, Box::new(owner?.clone()))),
        }
        for p in desc.params {
            param_tys.push(self.cx.ty_from_ref(&p.ty, span));
        }
        let ret = self.cx.ty_from_ref(&desc.ret, span);
        if param_tys.iter().any(|t| matches!(t, Ty::Error)) || matches!(ret, Ty::Error) {
            return None;
        }
        let mut locals = Vec::with_capacity(param_tys.len());
        let mut lifted_params = Vec::with_capacity(param_tys.len());
        let mut args = Vec::with_capacity(param_tys.len());
        for (i, ty) in param_tys.iter().enumerate() {
            let local = LocalId(i as u32);
            locals.push(LocalDecl {
                name: format!("__p{i}"),
                ty: ty.clone(),
                mutable: false,
                span,
            });
            lifted_params.push(local);
            args.push(mk(ExprKind::Local(local), ty.clone(), span));
        }
        let body = mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace,
                    id,
                    item,
                },
                args,
            },
            ret.clone(),
            span,
        );
        let fid = self.cx.reserve_closure_fn();
        self.closures.push(PendingClosure {
            id: fid,
            params: param_tys.clone(),
            ret: ret.clone(),
            body: Body {
                params: lifted_params,
                locals,
                value: body,
            },
            model: None,
        });
        let fn_ty = Ty::FnPtr(param_tys, Box::new(ret));
        Some(mk(ExprKind::FnPtr(fid), fn_ty, span))
    }

    /// Lift `model.update(|m| ...)` into a mutating method of `model` so VM
    /// execution runs it inside a native model-update transaction and commits
    /// field writes (`Op::ModelCommit`) on return.
    pub(super) fn lift_model_update(
        &mut self,
        model: crate::hir::DefId,
        recv_mut: Expr,
        arg: &syn::Expr,
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        let mut inner = arg;
        while let syn::Expr::Paren(p) = inner {
            inner = &p.expr;
        }
        let synth;
        let c = match inner {
            syn::Expr::Closure(c) => c,
            other => {
                let sp = syn::spanned::Spanned::span(other);
                synth = syn::parse_quote_spanned!(sp=> |__mirui_model| (#other)(__mirui_model));
                let syn::Expr::Closure(c) = &synth else {
                    unreachable!("closure syntax");
                };
                c
            }
        };
        if c.inputs.len() != 1 {
            self.error(
                codes::WRONG_ARG_COUNT,
                self.span(c),
                format!(
                    "expected a closure taking 1 argument, found {}",
                    c.inputs.len()
                ),
            );
            return err_expr(span);
        }
        let self_ty = Ty::Ref(true, Box::new(Ty::Adt(model)));
        let ret = expected.cloned().unwrap_or_else(|| self.vars.general());
        let lifted = self.lift_closure(c, &[self_ty], ret.clone(), false, false, Some(model));
        let ExprKind::FnPtr(fid) = lifted.fn_ptr.kind else {
            return err_expr(span);
        };
        let mut args = vec![recv_mut];
        if !lifted.stmts.is_empty() {
            args.push(lifted.env);
        }
        let call = mk(
            ExprKind::Call {
                callee: Callee::Fn(fid),
                args,
            },
            ret.clone(),
            span,
        );
        if lifted.stmts.is_empty() {
            return call;
        }
        mk(
            ExprKind::Block(Block {
                stmts: lifted.stmts,
                tail: Some(Box::new(call)),
            }),
            ret,
            span,
        )
    }
}
