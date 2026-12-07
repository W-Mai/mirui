//! Move checking, as rustc's borrow checker does it for moves: a value of a
//! type that is not `Copy` can be used once by value. After that it, or
//! the part of it that moved, cannot be used again until it is assigned a
//! new value (E0382), and nothing moves out from behind a reference or out
//! of an indexed element (E0507 / E0508).
//!
//! The check runs over each lowered body. The state is the set of moved
//! places, as a local and a field path, each with the position of its move.
//! Branches join by union, as a value moved on one path cannot be used
//! after the join. A loop body runs again with the moves of its earlier
//! iteration until nothing changes. Places rooted in a local the lowering
//! introduced (`__mir_*`) are the lowering's own and are not checked.

use std::collections::{BTreeMap, BTreeSet};

use crate::diag::{Diagnostic, Span, codes};
use crate::thir::*;

use super::Cx;
use super::borrows::{Access, LiveMap, Liveness, LoanMap, holders};

type Path = (LocalId, Vec<u32>);

/// Moved places with where they moved, and the borrows each local holds.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Flow {
    moved: BTreeMap<Path, Span>,
    pub loans: LoanMap,
}

/// The flow state; `None` once the code is unreachable.
pub(super) type State = Option<Flow>;

fn join(a: State, b: State) -> State {
    match (a, b) {
        (None, s) | (s, None) => s,
        (Some(mut a), Some(b)) => {
            for (k, v) in b.moved {
                a.moved.entry(k).or_insert(v);
            }
            for (k, v) in b.loans {
                a.loans.entry(k).or_default().extend(v);
            }
            Some(a)
        }
    }
}

struct Loop {
    label: LabelId,
    breaks: State,
    continues: State,
}

pub(super) struct Checker<'c, 'a> {
    cx: &'c Cx<'a>,
    pub body: &'c Body,
    diags: Vec<Diagnostic>,
    reported: BTreeSet<(Span, &'static str)>,
    loops: Vec<Loop>,
    /// Locals that can hold a borrow, and which of them are live after
    /// each expression.
    pub holders: BTreeSet<LocalId>,
    pub live: LiveMap,
    /// Borrows held by the calls being evaluated.
    pub temps: Vec<super::borrows::Loan>,
}

impl Cx<'_> {
    /// Check the moves of every lowered body that has no errors of its own.
    /// Like rustc, only once type checking found no errors.
    pub(crate) fn check_moves(&mut self) {
        if self.diags.has_errors() {
            return;
        }
        let mut diags = Vec::new();
        for f in self.fns.iter().flatten() {
            if f.prelude {
                continue;
            }
            let holders = holders(&f.body);
            let mut liveness = Liveness::new(&holders);
            if !holders.is_empty() {
                liveness.expr(&f.body.value, BTreeSet::new());
            }
            let live = liveness.map;
            let mut c = Checker {
                cx: self,
                body: &f.body,
                diags: Vec::new(),
                reported: BTreeSet::new(),
                loops: Vec::new(),
                holders,
                live,
                temps: Vec::new(),
            };
            let mut st = Some(Flow::default());
            c.consume(&f.body.value, &mut st);
            diags.extend(c.diags);
        }
        for d in diags {
            self.diags.push(d);
        }
    }
}

impl Checker<'_, '_> {
    pub(super) fn name(&self, l: LocalId) -> &str {
        &self.body.local(l).name
    }

    pub(super) fn generated(&self, l: LocalId) -> bool {
        self.name(l).starts_with("__mir_")
    }

    fn is_copy(&self, ty: &Ty) -> bool {
        match ty {
            // `&mut` arguments are reborrowed, not moved.
            Ty::Ref(..) => true,
            Ty::Generic(cs, args) if self.cx.closure_struct() == Some(*cs) => {
                args.get(1).is_none_or(|env| self.is_copy(env))
            }
            Ty::Tuple(ts) => ts.iter().all(|t| self.is_copy(t)),
            Ty::Array(t, _) | Ty::Option(t) => self.is_copy(t),
            Ty::Result(a, b) => self.is_copy(a) && self.is_copy(b),
            Ty::Range(..) => false,
            Ty::Infer(_) | Ty::Opaque(_) | Ty::Param(_) => true,
            _ => self.cx.is_copy(ty),
        }
    }

    pub(super) fn report(&mut self, span: Span, kind: &'static str, d: Diagnostic) {
        if self.reported.insert((span, kind)) {
            self.diags.push(d);
        }
    }

    /// Name and type of field `i` of a struct type.
    pub(super) fn field_of(&self, ty: &Ty, i: u32) -> Option<(String, Ty)> {
        let (Ty::Adt(id) | Ty::Generic(id, _)) = ty else {
            return None;
        };
        let adt = self.cx.adts.get(id)?.as_ref()?;
        let f = adt.variants.first()?.fields.get(i as usize)?;
        Some((f.name.clone(), f.ty.clone()))
    }

    fn show_path(&self, p: &Path, ty: Option<&Ty>) -> String {
        let mut s = self.name(p.0).to_string();
        let mut cur = Some(self.body.local(p.0).ty.clone());
        for &i in &p.1 {
            let field = cur.as_ref().and_then(|t| self.field_of(t, i));
            let named = match &field {
                Some((n, _)) if !n.is_empty() => n.clone(),
                _ => i.to_string(),
            };
            s.push('.');
            s.push_str(&named);
            cur = field.map(|(_, t)| t).or_else(|| match &cur {
                Some(Ty::Tuple(ts)) => ts.get(i as usize).cloned(),
                _ => None,
            });
        }
        let _ = ty;
        s
    }

    /// The place `e` names as a local and fields, when it is one.
    fn place(&self, e: &Expr) -> Option<Path> {
        match &e.kind {
            ExprKind::Local(l) => Some((*l, Vec::new())),
            ExprKind::Field(b, i) => {
                let mut p = self.place(b)?;
                p.1.push(*i);
                Some(p)
            }
            _ => None,
        }
    }

    /// Report a use of `p` if it, a part of it, or what contains it moved.
    fn check_use(&mut self, p: &Path, span: Span, st: &State) {
        let Some(Flow { moved, .. }) = st else {
            return;
        };
        if self.generated(p.0) {
            return;
        }
        let hit = moved
            .iter()
            .find(|((l, f), _)| *l == p.0 && (f.starts_with(&p.1) || p.1.starts_with(f)));
        if let Some(((l, f), at)) = hit {
            let partly = f.len() > p.1.len();
            let what = self.show_path(p, None);
            let msg = if partly {
                format!("use of partially moved value: `{what}`")
            } else {
                format!("use of moved value: `{what}`")
            };
            let moved_name = self.show_path(&(*l, f.clone()), None);
            let d = Diagnostic::error(codes::USE_AFTER_MOVE, span, msg).note(format!(
                "`{moved_name}` moved at {}:{}, and its type does not implement `Copy`",
                at.line, at.col
            ));
            self.report(span, "use", d);
        }
    }

    fn move_place(&mut self, p: Path, ty: &Ty, span: Span, st: &mut State) {
        self.check_use(&p, span, st);
        if self.is_copy(ty) || self.generated(p.0) {
            return;
        }
        if let Some(m) = st {
            m.moved.insert(p, span);
        }
    }

    /// Whether the place `e` is reached through a reference or an index,
    /// and which: moving out of it is an error.
    fn borrowed_base(&self, e: &Expr) -> Option<&'static str> {
        match &e.kind {
            ExprKind::Deref(b) if Self::root_local(b) => Some("deref"),
            ExprKind::Deref(_) => None,
            ExprKind::Index(b, _) => {
                if self.root_generated(b) {
                    None
                } else {
                    Some("index")
                }
            }
            ExprKind::Field(b, _) => self.borrowed_base(b),
            _ => None,
        }
    }

    /// Whether the place `e` is rooted in a local (not a temporary or a
    /// static the API reads).
    fn root_local(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Local(_) => true,
            ExprKind::Field(b, _) | ExprKind::Index(b, _) | ExprKind::Deref(b) => {
                Self::root_local(b)
            }
            _ => false,
        }
    }

    fn root_generated(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Local(l) => self.generated(*l),
            ExprKind::Field(b, _) | ExprKind::Index(b, _) | ExprKind::Deref(b) => {
                self.root_generated(b)
            }
            _ => false,
        }
    }

    fn move_out_error(&mut self, kind: &'static str, e: &Expr) {
        if self.root_generated(e) {
            return;
        }
        let ty = self.cx.ty_name(&e.ty);
        let (code, msg) = match kind {
            "index" => (
                codes::MOVE_OUT_OF_BORROW,
                format!("cannot move out of an indexed element: `{ty}` does not implement `Copy`"),
            ),
            _ => (
                codes::MOVE_OUT_OF_BORROW,
                format!(
                    "cannot move out of a value behind a reference: `{ty}` does not implement `Copy`"
                ),
            ),
        };
        let d = Diagnostic::error(code, e.span, msg);
        self.report(e.span, "out", d);
    }

    /// Use `e` as a place without moving it (length, comparison, match).
    fn read_place(&mut self, e: &Expr, st: &mut State) {
        self.access(e, Access::Read, e, st);
        self.read_moves(e, st);
    }

    /// The moves side of using `e` as a place.
    pub(super) fn read_moves(&mut self, e: &Expr, st: &mut State) {
        if let Some(p) = self.place(e) {
            self.check_use(&p, e.span, st);
            return;
        }
        match &e.kind {
            ExprKind::Field(b, _) | ExprKind::Deref(b) => self.read_moves(b, st),
            ExprKind::Index(b, i) => {
                self.read_moves(b, st);
                self.consume(i, st);
            }
            _ => self.consume(e, st),
        }
    }

    /// Evaluate `e` as a value: a place of a non-`Copy` type moves.
    fn consume(&mut self, e: &Expr, st: &mut State) {
        if st.is_none() {
            return;
        }
        match &e.kind {
            ExprKind::Local(_) | ExprKind::Field(..) if self.place(e).is_some() => {
                let p = self.place(e).expect("place");
                let kind = if self.is_copy(&e.ty) {
                    Access::Read
                } else {
                    Access::Move
                };
                self.access(e, kind, e, st);
                self.move_place(p, &e.ty, e.span, st);
            }
            ExprKind::Field(b, _) => {
                if !self.is_copy(&e.ty)
                    && let Some(kind) = self.borrowed_base(b)
                {
                    self.move_out_error(kind, e);
                }
                self.access(e, Access::Read, e, st);
                self.read_moves(b, st);
            }
            ExprKind::Deref(inner) => {
                if !self.is_copy(&e.ty) && Self::root_local(inner) {
                    self.move_out_error("deref", e);
                }
                self.access(e, Access::Read, e, st);
                self.read_moves(inner, st);
            }
            ExprKind::Index(b, i) => {
                self.read_place(b, st);
                self.consume(i, st);
                if !self.is_copy(&e.ty) && !self.root_generated(b) {
                    self.move_out_error("index", e);
                }
            }
            ExprKind::Ref(m, inner) => {
                self.access(inner, Access::Borrow(*m), e, st);
                self.read_moves(inner, st);
            }
            ExprKind::Len(x) | ExprKind::VariantIndex(x) => self.read_place(x, st),
            ExprKind::SubSlice {
                base, start, end, ..
            } => {
                self.read_place(base, st);
                for b in [start, end].into_iter().flatten() {
                    self.consume(b, st);
                }
            }
            ExprKind::Unsize(x) | ExprKind::Cast(x) | ExprKind::Unary(_, x) => self.consume(x, st),
            ExprKind::Repeat(x, _) => self.consume(x, st),
            // Comparisons take their operands by reference.
            ExprKind::Binary(op, a, b) if op.is_comparison() => {
                self.read_place(a, st);
                self.read_place(b, st);
            }
            ExprKind::Binary(_, a, b) | ExprKind::VecRepeat(a, b) => {
                self.consume(a, st);
                self.consume(b, st);
            }
            ExprKind::Logic(_, a, b) => {
                self.consume(a, st);
                let mut rhs = st.clone();
                self.consume(b, &mut rhs);
                *st = join(st.take(), rhs);
            }
            ExprKind::Assign(l, r) => {
                self.consume(r, st);
                self.access(l, Access::Assign, e, st);
                self.assign(l, st);
                self.assign_loans(l, r, st);
            }
            ExprKind::AssignOp(_, l, r) => {
                self.consume(r, st);
                self.access(l, Access::Assign, e, st);
                self.read_moves(l, st);
            }
            ExprKind::Call { callee, args } => self.call(e, callee, args, st),
            ExprKind::Adt { fields: xs, .. }
            | ExprKind::Tuple(xs)
            | ExprKind::Array(xs)
            | ExprKind::VecLit(xs)
            | ExprKind::Command { args: xs, .. } => {
                for x in xs {
                    self.consume(x, st);
                }
            }
            ExprKind::LangVariant { value, .. } => {
                if let Some(v) = value {
                    self.consume(v, st);
                }
            }
            // A `ui!` tree passes its prop values to the widgets it builds.
            ExprKind::Ui(tree) => {
                for x in tree.exprs() {
                    self.consume(x, st);
                }
            }
            ExprKind::Block(b) => self.block(b, st),
            ExprKind::If {
                cond,
                then,
                otherwise,
            } => {
                self.consume(cond, st);
                let mut a = st.clone();
                self.consume(then, &mut a);
                let mut b = st.clone();
                if let Some(o) = otherwise {
                    self.consume(o, &mut b);
                }
                *st = join(a, b);
            }
            ExprKind::Match { scrutinee, arms } => self.match_expr(scrutinee, arms, st),
            ExprKind::Loop { label, body } | ExprKind::Query { label, body, .. } => {
                self.loop_expr(*label, body, st)
            }
            ExprKind::Break { label, value } => {
                if let Some(v) = value {
                    self.consume(v, st);
                }
                if let Some(l) = self.loops.iter_mut().rev().find(|l| l.label == *label) {
                    l.breaks = join(l.breaks.take(), st.clone());
                }
                *st = None;
            }
            ExprKind::Continue(label) => {
                if let Some(l) = self.loops.iter_mut().rev().find(|l| l.label == *label) {
                    l.continues = join(l.continues.take(), st.clone());
                }
                *st = None;
            }
            ExprKind::Return(v) | ExprKind::Trap(_, v) => {
                if let Some(v) = v {
                    self.consume(v, st);
                }
                *st = None;
            }
            ExprKind::Local(_)
            | ExprKind::Lit(_)
            | ExprKind::Const(_)
            | ExprKind::Static(_)
            | ExprKind::FnPtr(_)
            | ExprKind::ComponentRow { .. }
            | ExprKind::ResourceRow { .. }
            | ExprKind::HasComponent { .. }
            | ExprKind::ModuleEvent(_)
            | ExprKind::ModelHandle(_)
            | ExprKind::Error => {}
        }
        if matches!(e.ty, Ty::Never) {
            *st = None;
        }
    }

    /// Arguments move, except where the callee borrows them: the receiver
    /// of a built-in method and every formatting argument (passed as values
    /// to the code generator), and the `&self` / `&T` parameters of a
    /// described function.
    fn call(&mut self, call: &Expr, callee: &Callee, args: &[Expr], st: &mut State) {
        let borrowed = |i: usize| -> bool {
            match callee {
                Callee::Intrinsic(name) => name.starts_with("fmt::") || i == 0,
                Callee::Native { item, .. } => {
                    let desc = match item {
                        mirui_schema::api::CallableRef::Method { item, .. }
                        | mirui_schema::api::CallableRef::Fn { item, .. }
                        | mirui_schema::api::CallableRef::ModelMethod { item, .. }
                        | mirui_schema::api::CallableRef::Command(item) => *item,
                        _ => return false,
                    };
                    let has_recv = !matches!(desc.receiver, mirui_schema::api::Receiver::None);
                    if has_recv && i == 0 {
                        return !matches!(desc.receiver, mirui_schema::api::Receiver::Value);
                    }
                    let k = if has_recv { i - 1 } else { i };
                    desc.params.get(k).is_some_and(|p| {
                        matches!(
                            p.ty,
                            mirui_schema::api::TyRef::Ref(_)
                                | mirui_schema::api::TyRef::RefMut(_)
                                | mirui_schema::api::TyRef::Str
                        )
                    })
                }
                _ => false,
            }
        };
        if let Callee::Indirect(f) = callee {
            self.consume(f, st);
        }
        let mut eval = |c: &mut Self, i: usize, st: &mut State| {
            if borrowed(i) {
                c.read_place(&args[i], st);
            } else {
                c.consume(&args[i], st);
            }
        };
        self.call_borrows(call, args, &mut eval, st);
    }

    /// `place = value`: the place holds a value again.
    fn assign(&mut self, l: &Expr, st: &mut State) {
        let Some(p) = self.place(l) else {
            return self.read_moves(l, st);
        };
        if let Some(m) = st {
            // Assigning into a field of a moved value (E0382 in rustc).
            let whole = m
                .moved
                .iter()
                .find(|((ml, mf), _)| *ml == p.0 && mf.len() < p.1.len() && p.1.starts_with(mf))
                .map(|(k, _)| k.clone());
            if whole.is_some() {
                self.check_use(&p, l.span, st);
                return;
            }
        }
        if let Some(m) = st {
            m.moved
                .retain(|(ml, mf), _| !(*ml == p.0 && mf.starts_with(&p.1)));
        }
    }

    fn block(&mut self, b: &Block, st: &mut State) {
        for s in &b.stmts {
            match s {
                Stmt::Expr(e) => self.consume(e, st),
                Stmt::Let {
                    pat,
                    init,
                    otherwise,
                    ..
                } => {
                    if let Some(init) = init {
                        self.bind(pat, init, st);
                        self.bind_loans(pat, init, st);
                    }
                    if let Some(o) = otherwise {
                        let mut alt = st.clone();
                        self.consume(o, &mut alt);
                        *st = join(st.take(), alt);
                    }
                    self.reinit(pat, st);
                }
            }
        }
        if let Some(t) = &b.tail {
            self.consume(t, st);
        }
    }

    /// Locals a pattern binds hold fresh values.
    fn reinit(&self, pat: &Pat, st: &mut State) {
        let mut locals = Vec::new();
        pat_locals(pat, &mut locals);
        if let Some(m) = st {
            m.moved.retain(|(l, _), _| !locals.contains(l));
        }
    }

    /// Match `init` against `pat`: by-value bindings move what they bind.
    fn bind(&mut self, pat: &Pat, init: &Expr, st: &mut State) {
        // Formatting arguments are borrowed.
        if let PatKind::Binding { local, .. } = &pat.kind
            && ["__mir_fmt", "__mir_dbg", "__mir_shown"]
                .iter()
                .any(|p| self.name(*local).starts_with(p))
        {
            return self.read_place(init, st);
        }
        match self.place(init) {
            Some(p) if !self.generated(p.0) => {
                let kind = if self.binds_by_value(pat) {
                    Access::Move
                } else {
                    Access::Read
                };
                self.access(init, kind, init, st);
                self.check_use(&p, init.span, st);
                self.pat_moves(pat, Some(p), false, init.span, st);
            }
            _ => {
                if self.binds_by_value(pat) {
                    self.consume(init, st);
                } else {
                    self.read_place(init, st);
                }
            }
        }
    }

    fn binds_by_value(&self, pat: &Pat) -> bool {
        match &pat.kind {
            PatKind::Binding { local, by_ref, sub } => {
                (by_ref.is_none() && !self.is_copy(&self.body.local(*local).ty))
                    || sub.as_ref().is_some_and(|s| self.binds_by_value(s))
            }
            PatKind::Tuple(ps) | PatKind::Or(ps) => ps.iter().any(|p| self.binds_by_value(p)),
            PatKind::Adt { fields, .. } => fields.iter().any(|(_, p)| self.binds_by_value(p)),
            PatKind::LangVariant { value, .. } => {
                value.as_ref().is_some_and(|p| self.binds_by_value(p))
            }
            PatKind::Deref(p) => self.binds_by_value(p),
            PatKind::Slice {
                prefix,
                rest,
                suffix,
            } => prefix
                .iter()
                .chain(suffix)
                .chain(rest.as_deref())
                .any(|p| self.binds_by_value(p)),
            PatKind::Wild | PatKind::Lit(_) | PatKind::Range { .. } => false,
        }
    }

    /// The moves of matching the place `at` (when it is one) against `pat`.
    fn pat_moves(
        &mut self,
        pat: &Pat,
        at: Option<Path>,
        behind_ref: bool,
        span: Span,
        st: &mut State,
    ) {
        let sub = |at: &Option<Path>, i: u32| {
            at.clone().map(|mut p| {
                p.1.push(i);
                p
            })
        };
        match &pat.kind {
            PatKind::Binding {
                local,
                by_ref,
                sub: inner,
            } => {
                let ty = self.body.local(*local).ty.clone();
                if by_ref.is_none() && !self.is_copy(&ty) {
                    if behind_ref {
                        let d = Diagnostic::error(
                            codes::MOVE_OUT_OF_BORROW,
                            pat.span,
                            format!(
                                "cannot move out of a value behind a reference: `{}` does not implement `Copy`",
                                self.cx.ty_name(&ty)
                            ),
                        )
                        .help("bind by reference with `ref`, or match on a reference");
                        self.report(pat.span, "out", d);
                    } else if let Some(p) = at.clone() {
                        self.move_place(p, &ty, span, st);
                    }
                }
                if let Some(s) = inner {
                    self.pat_moves(s, at, behind_ref, span, st);
                }
            }
            PatKind::Tuple(ps) => {
                for (i, p) in ps.iter().enumerate() {
                    self.pat_moves(p, sub(&at, i as u32), behind_ref, span, st);
                }
            }
            PatKind::Adt { fields, .. } => {
                for (i, p) in fields {
                    self.pat_moves(p, sub(&at, *i), behind_ref, span, st);
                }
            }
            PatKind::LangVariant { value: Some(p), .. } => {
                self.pat_moves(p, sub(&at, 0), behind_ref, span, st)
            }
            PatKind::Deref(p) => self.pat_moves(p, None, true, span, st),
            PatKind::Or(ps) => {
                for p in ps {
                    self.pat_moves(p, at.clone(), behind_ref, span, st);
                }
            }
            PatKind::Slice { .. }
            | PatKind::LangVariant { value: None, .. }
            | PatKind::Wild
            | PatKind::Lit(_)
            | PatKind::Range { .. } => {}
        }
    }

    fn match_expr(&mut self, scrutinee: &Expr, arms: &[Arm], st: &mut State) {
        let place = self.place(scrutinee).filter(|p| !self.generated(p.0));
        let behind_ref =
            matches!(scrutinee.kind, ExprKind::Deref(_)) && !self.root_generated(scrutinee);
        match &place {
            Some(p) => {
                let kind = if arms.iter().any(|a| self.binds_by_value(&a.pat)) {
                    Access::Move
                } else {
                    Access::Read
                };
                self.access(scrutinee, kind, scrutinee, st);
                self.check_use(p, scrutinee.span, st);
            }
            None if behind_ref => self.read_place(scrutinee, st),
            None => {
                if arms.iter().any(|a| self.binds_by_value(&a.pat)) {
                    self.consume(scrutinee, st);
                } else {
                    self.read_place(scrutinee, st);
                }
            }
        }
        let mut out: State = None;
        let entry = st.clone();
        for arm in arms {
            let mut a = entry.clone();
            if place.is_some() || behind_ref {
                self.pat_moves(&arm.pat, place.clone(), behind_ref, scrutinee.span, &mut a);
            }
            self.reinit(&arm.pat, &mut a);
            self.bind_loans(&arm.pat, scrutinee, &mut a);
            if let Some(g) = &arm.guard {
                self.consume(g, &mut a);
            }
            self.consume(&arm.body, &mut a);
            out = join(out, a);
        }
        if arms.is_empty() {
            out = None;
        }
        *st = out;
    }

    fn loop_expr(&mut self, label: LabelId, body: &Expr, st: &mut State) {
        let mut head = st.clone();
        let mut exit: State = None;
        for _ in 0..4 {
            self.loops.push(Loop {
                label,
                breaks: None,
                continues: None,
            });
            let mut s = head.clone();
            self.consume(body, &mut s);
            let l = self.loops.pop().expect("loop");
            exit = l.breaks;
            let back = join(s, l.continues);
            let next = join(head.clone(), back);
            if next == head {
                break;
            }
            head = next;
        }
        *st = exit;
    }
}

pub(super) fn pat_locals(pat: &Pat, out: &mut Vec<LocalId>) {
    match &pat.kind {
        PatKind::Binding { local, sub, .. } => {
            out.push(*local);
            if let Some(s) = sub {
                pat_locals(s, out);
            }
        }
        PatKind::Tuple(ps) | PatKind::Or(ps) => ps.iter().for_each(|p| pat_locals(p, out)),
        PatKind::Adt { fields, .. } => fields.iter().for_each(|(_, p)| pat_locals(p, out)),
        PatKind::LangVariant { value: Some(p), .. } | PatKind::Deref(p) => pat_locals(p, out),
        PatKind::Slice {
            prefix,
            rest,
            suffix,
        } => prefix
            .iter()
            .chain(suffix)
            .chain(rest.as_deref())
            .for_each(|p| pat_locals(p, out)),
        _ => {}
    }
}
