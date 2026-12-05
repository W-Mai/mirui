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
}

/// One projection of a place path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Proj {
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
        NativeClosures {
            generic,
            captures: Vec::new(),
        }
    }

    /// The type of a described parameter or result, with the method's type
    /// parameter fixed by this call.
    pub(crate) fn native_ty(&mut self, closures: &NativeClosures, t: &TyRef, span: Span) -> Ty {
        match (t, &closures.generic) {
            (TyRef::Generic(_), Some(g)) => g.clone(),
            _ => self.cx.ty_from_ref(t, span),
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
        for (input, ty) in c.inputs.iter().zip(&arg_tys) {
            let pspan = self.span(input);
            let by_ref = match self.shallow(ty) {
                Ty::Ref(false, inner) if !matches!(*inner, Ty::Str | Ty::Slice(_)) => Some(*inner),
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
        closures.captures.extend(uses.iter().cloned().map(|mut u| {
            // A `move` closure copies the values in before the call.
            if move_captures {
                u.mutable = false;
            }
            u
        }));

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
        let lifted_params: Vec<LocalId> = std::iter::once(LocalId(0))
            .chain(params.iter().map(|p| LocalId(1 + p.0 - start)))
            .collect();
        let id = self.cx.reserve_closure_fn();
        let mut fn_params = vec![env_param_ty.clone()];
        fn_params.extend(wire_tys);
        self.closures.push(PendingClosure {
            id,
            params: fn_params.clone(),
            ret: ret.clone(),
            body: Body {
                params: lifted_params,
                locals,
                value: body,
            },
        });

        // `(fn pointer, &env)` in the caller.
        let fn_ty = Ty::FnPtr(fn_params, Box::new(ret));
        let pair_ty = Ty::Tuple(vec![fn_ty.clone(), env_param_ty.clone()]);
        let fn_ptr = mk(ExprKind::FnPtr(id), fn_ty, span);
        if captured.is_empty() {
            let zero = mk(ExprKind::Lit(Lit::Int(0)), env_ty, span);
            return Some(mk(ExprKind::Tuple(vec![fn_ptr, zero]), pair_ty, span));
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
        let env_ref = mk(
            ExprKind::Ref(env_mut, Box::new(mk(ExprKind::Local(env), env_ty, span))),
            env_param_ty,
            span,
        );
        Some(mk(
            ExprKind::Block(Block {
                stmts: vec![Stmt::Let {
                    pat,
                    init: Some(init),
                    otherwise: None,
                    span,
                }],
                tail: Some(Box::new(mk(
                    ExprKind::Tuple(vec![fn_ptr, env_ref]),
                    pair_ty.clone(),
                    span,
                ))),
            }),
            pair_ty,
            span,
        ))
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
                    model: None,
                    public: false,
                    system: false,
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
        self.instance_keys.push((self.krate.root, None, Vec::new()));
        id
    }

    fn define_closure_fn(&mut self, id: FnId, def: FnDef) {
        if let Some(slot) = self.fns.get_mut(id.0 as usize) {
            *slot = Some(def);
        }
    }
}

/// Whether one path is a prefix of the other: the places overlap.
fn overlaps(a: &[Proj], b: &[Proj]) -> bool {
    a.iter().zip(b).all(|(x, y)| x == y)
}

/// The root local and path of a place expression; an index covers the
/// whole indexed place.
fn place_path(e: &Expr) -> Option<(LocalId, Vec<Proj>)> {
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
        | ExprKind::ModuleEvent(_)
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
        | ExprKind::ModuleEvent(_)
        | ExprKind::Error => {}
    }
}
