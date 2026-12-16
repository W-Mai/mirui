//! Borrow conflicts, as rustc's borrow checker finds them within what the
//! subset allows. References cannot be stored in structs or returned, so
//! every borrow is held by a local of the body (a reference, an `Option`
//! of one, a closure's environment, a lowered iterator) or by a call for
//! its duration. A borrow is live while the local holding it is used later
//! (non-lexical lifetimes); while it is live, the borrowed place is not
//! borrowed mutably, assigned or moved, and a mutable borrow also excludes
//! reads (E0499, E0502, E0503, E0505, E0506).
//!
//! The move checker walks the body forward and reports each access of a
//! place here. Which locals are live after an expression comes from a
//! backward pass over the same evaluation order. A method receiver the
//! lowering borrows mutably (`v.push(v.len())`) is a two-phase borrow, as
//! in rustc: shared until the arguments are evaluated, mutable at the call.
//! Places in the lowering's own locals (`__mir_*`) are not checked, but the
//! borrows those locals hold of the code's places are.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::diag::{Diagnostic, Span, codes};
use crate::thir::*;

use super::closure::{Proj, overlaps, place_path};
use super::moves::{Checker, State};

/// A borrow of a place.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Loan {
    pub local: LocalId,
    pub path: Vec<Proj>,
    pub mutable: bool,
    pub span: Span,
}

pub(super) type Loans = BTreeSet<Loan>;

/// The locals live after each expression, keyed by its address.
pub(super) type LiveMap = HashMap<*const Expr, BTreeSet<LocalId>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    Read,
    Borrow(bool),
    Assign,
    Move,
}

impl Access {
    fn mutable(self) -> bool {
        !matches!(self, Access::Read | Access::Borrow(false))
    }
}

/// Whether a value of type `ty` can hold a borrow.
pub(super) fn may_borrow(ty: &Ty) -> bool {
    match ty {
        Ty::Ref(..) => true,
        Ty::Tuple(ts) | Ty::Generic(_, ts) => ts.iter().any(may_borrow),
        Ty::Array(t, _)
        | Ty::Slice(t)
        | Ty::Option(t)
        | Ty::Vec(t)
        | Ty::Cow(t)
        | Ty::Signal(t)
        | Ty::ModelList(t, _)
        | Ty::ModelSet(t, _)
        | Ty::ArrayParam(t, _)
        | Ty::Range(t, _) => may_borrow(t),
        Ty::Result(a, b) | Ty::ModelMap(a, b, _) => may_borrow(a) || may_borrow(b),
        _ => false,
    }
}

/// The locals of `body` that can hold a borrow.
pub(super) fn holders(body: &Body) -> BTreeSet<LocalId> {
    (0..body.locals.len())
        .map(|i| LocalId(i as u32))
        .filter(|l| may_borrow(&body.local(*l).ty))
        .collect()
}

struct LiveLoop {
    label: LabelId,
    exit: BTreeSet<LocalId>,
    head: BTreeSet<LocalId>,
}

/// The backward pass: which holders are live after each expression.
pub(super) struct Liveness<'h> {
    holders: &'h BTreeSet<LocalId>,
    pub map: LiveMap,
    loops: Vec<LiveLoop>,
}

type Live = BTreeSet<LocalId>;

impl<'h> Liveness<'h> {
    pub fn new(holders: &'h BTreeSet<LocalId>) -> Self {
        Liveness {
            holders,
            map: HashMap::new(),
            loops: Vec::new(),
        }
    }

    fn seq<'e>(&mut self, xs: impl DoubleEndedIterator<Item = &'e Expr>, after: Live) -> Live {
        xs.rev().fold(after, |live, x| self.expr(x, live))
    }

    /// The live set before `e`, given the one after it.
    pub fn expr(&mut self, e: &Expr, after: Live) -> Live {
        let after = if matches!(e.ty, Ty::Never) {
            Live::new()
        } else {
            after
        };
        self.map.insert(e as *const Expr, after.clone());
        match &e.kind {
            ExprKind::Local(l) => {
                let mut live = after;
                if self.holders.contains(l) {
                    live.insert(*l);
                }
                live
            }
            ExprKind::Field(x, _)
            | ExprKind::Deref(x)
            | ExprKind::Ref(_, x)
            | ExprKind::Len(x)
            | ExprKind::VariantIndex(x)
            | ExprKind::Unsize(x)
            | ExprKind::Cast(x)
            | ExprKind::Unary(_, x)
            | ExprKind::Repeat(x, _) => self.expr(x, after),
            ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::VecRepeat(a, b) => {
                self.seq([&**a, &**b].into_iter(), after)
            }
            ExprKind::SubSlice {
                base, start, end, ..
            } => {
                let xs = std::iter::once(&**base)
                    .chain(start.as_deref())
                    .chain(end.as_deref());
                let xs: Vec<&Expr> = xs.collect();
                self.seq(xs.into_iter(), after)
            }
            ExprKind::Logic(_, a, b) => {
                let mut mid = self.expr(b, after.clone());
                mid.extend(after);
                self.expr(a, mid)
            }
            ExprKind::Assign(l, r) => {
                let mid = match &l.kind {
                    ExprKind::Local(h) => {
                        self.map.insert(&**l as *const Expr, after.clone());
                        let mut live = after;
                        live.remove(h);
                        live
                    }
                    _ => self.expr(l, after),
                };
                self.expr(r, mid)
            }
            ExprKind::AssignOp(_, l, r) => {
                let mid = self.expr(l, after);
                self.expr(r, mid)
            }
            ExprKind::Call { callee, args } => {
                let live = self.seq(args.iter(), after);
                match callee {
                    Callee::Indirect(f) => self.expr(f, live),
                    _ => live,
                }
            }
            ExprKind::Adt { fields: xs, .. }
            | ExprKind::Tuple(xs)
            | ExprKind::Array(xs)
            | ExprKind::VecLit(xs)
            | ExprKind::Command { args: xs, .. } => self.seq(xs.iter(), after),
            ExprKind::LangVariant { value, .. } => match value {
                Some(v) => self.expr(v, after),
                None => after,
            },
            ExprKind::Ui(tree) => self.seq(tree.exprs().into_iter(), after),
            ExprKind::Block(b) => self.block(b, after),
            ExprKind::If {
                cond,
                then,
                otherwise,
            } => {
                let mut mid = self.expr(then, after.clone());
                match otherwise {
                    Some(o) => mid.extend(self.expr(o, after)),
                    None => mid.extend(after),
                }
                self.expr(cond, mid)
            }
            ExprKind::Match { scrutinee, arms } => {
                let mut mid = Live::new();
                for arm in arms {
                    let mut live = self.expr(&arm.body, after.clone());
                    if let Some(g) = &arm.guard {
                        live = self.expr(g, live);
                    }
                    let mut bound = Vec::new();
                    super::moves::pat_locals(&arm.pat, &mut bound);
                    for l in bound {
                        live.remove(&l);
                    }
                    mid.extend(live);
                }
                self.expr(scrutinee, mid)
            }
            ExprKind::Loop { label, body } | ExprKind::Query { label, body, .. } => {
                let mut head = Live::new();
                for _ in 0..8 {
                    self.loops.push(LiveLoop {
                        label: *label,
                        exit: after.clone(),
                        head: head.clone(),
                    });
                    let next = self.expr(body, head.clone());
                    self.loops.pop();
                    if next == head {
                        break;
                    }
                    head.extend(next);
                }
                head
            }
            ExprKind::Break { label, value } => {
                let exit = self
                    .loops
                    .iter()
                    .rev()
                    .find(|l| l.label == *label)
                    .map(|l| l.exit.clone())
                    .unwrap_or_default();
                match value {
                    Some(v) => self.expr(v, exit),
                    None => exit,
                }
            }
            ExprKind::Continue(label) => self
                .loops
                .iter()
                .rev()
                .find(|l| l.label == *label)
                .map(|l| l.head.clone())
                .unwrap_or_default(),
            ExprKind::Return(v) | ExprKind::Trap(_, v) => match v {
                Some(v) => self.expr(v, Live::new()),
                None => Live::new(),
            },
            ExprKind::Lit(_)
            | ExprKind::Const(_)
            | ExprKind::Static(_)
            | ExprKind::FnPtr(_)
            | ExprKind::ComponentRow { .. }
            | ExprKind::ResourceRow { .. }
            | ExprKind::HasComponent { .. }
            | ExprKind::ModuleEvent(_)
            | ExprKind::ModelHandle(_)
            | ExprKind::Error => after,
        }
    }

    fn block(&mut self, b: &Block, after: Live) -> Live {
        let mut live = match &b.tail {
            Some(t) => self.expr(t, after),
            None => after,
        };
        for s in b.stmts.iter().rev() {
            live = match s {
                Stmt::Expr(e) => self.expr(e, live),
                Stmt::Let {
                    pat,
                    init,
                    otherwise,
                    ..
                } => {
                    let mut bound = Vec::new();
                    super::moves::pat_locals(pat, &mut bound);
                    for l in bound {
                        live.remove(&l);
                    }
                    if let Some(o) = otherwise {
                        live.extend(self.expr(o, Live::new()));
                    }
                    match init {
                        Some(i) => self.expr(i, live),
                        None => live,
                    }
                }
            };
        }
        live
    }
}

impl Checker<'_, '_> {
    fn loans_of(&self, l: LocalId, st: &State) -> Loans {
        st.as_ref()
            .and_then(|f| f.loans.get(&l).cloned())
            .unwrap_or_default()
    }

    /// The borrows a borrow of the place `e` takes: the place itself, and
    /// what the local it is reached through borrows.
    fn place_loans(&self, e: &Expr, mutable: bool, span: Span, st: &State) -> Loans {
        let Some((local, path)) = place_path(e) else {
            // A reborrow through a temporary reference (e.g. String -> &str)
            // carries the reference's loans, even when the pointee is unsized.
            if let ExprKind::Deref(reference) = &e.kind {
                return self.value_loans(reference, st);
            }
            return self.value_loans(e, st);
        };
        let mut out = self.loans_of(local, st);
        if !self.generated(local) {
            out.insert(Loan {
                local,
                path,
                mutable,
                span,
            });
        }
        out
    }

    /// The borrows the value of `e` holds.
    pub(super) fn value_loans(&self, e: &Expr, st: &State) -> Loans {
        if !may_borrow(&e.ty) {
            return Loans::new();
        }
        let union = |xs: &mut dyn Iterator<Item = &Expr>| {
            let mut out = Loans::new();
            for x in xs {
                out.extend(self.value_loans(x, st));
            }
            out
        };
        match &e.kind {
            ExprKind::Ref(m, inner) => self.place_loans(inner, *m, e.span, st),
            ExprKind::Local(l) => self.loans_of(*l, st),
            ExprKind::Field(..) | ExprKind::Deref(_) | ExprKind::Index(..) => match place_path(e) {
                Some((l, _)) => self.loans_of(l, st),
                None => Loans::new(),
            },
            ExprKind::Block(b) => match &b.tail {
                Some(t) => self.value_loans(t, st),
                None => Loans::new(),
            },
            ExprKind::If {
                then, otherwise, ..
            } => union(&mut std::iter::once(&**then).chain(otherwise.as_deref())),
            ExprKind::Match { arms, .. } => union(&mut arms.iter().map(|a| &a.body)),
            ExprKind::Call { callee, args } => {
                let mut out = union(&mut args.iter());
                // A built-in method that returns a reference borrows its
                // receiver, which it takes as a place.
                if let (Callee::Intrinsic(_), Some(recv)) = (callee, args.first())
                    && !may_borrow(&recv.ty)
                    && place_path(recv).is_some()
                {
                    out.extend(self.place_loans(recv, has_mut_ref(&e.ty), recv.span, st));
                }
                out
            }
            ExprKind::Adt { fields: xs, .. }
            | ExprKind::Tuple(xs)
            | ExprKind::Array(xs)
            | ExprKind::VecLit(xs) => union(&mut xs.iter()),
            ExprKind::LangVariant { value, .. } => union(&mut value.as_deref().into_iter()),
            ExprKind::SubSlice { base: x, .. }
            | ExprKind::Unsize(x)
            | ExprKind::Cast(x)
            | ExprKind::Repeat(x, _) => self.value_loans(x, st),
            _ => Loans::new(),
        }
    }

    /// The locals `pat` binds hold the borrows of the value they bind, and
    /// a `ref` binding borrows the matched place.
    pub(super) fn bind_loans(&mut self, pat: &Pat, init: &Expr, st: &mut State) {
        if self.holders.is_empty() {
            return;
        }
        let value = self.value_loans(init, st);
        let mut bound = Vec::new();
        binding_modes(pat, &mut bound);
        let Some(f) = st else {
            return;
        };
        for (l, by_ref) in bound {
            if !self.holders.contains(&l) {
                continue;
            }
            let mut loans = value.clone();
            if let Some(m) = by_ref {
                loans.extend(self.place_loans(init, m, pat.span, &Some(f.clone())));
            }
            f.loans.insert(l, loans);
        }
    }

    /// `l = r` for a local `l` that holds borrows: it now holds those of `r`.
    pub(super) fn assign_loans(&mut self, l: &Expr, r: &Expr, st: &mut State) {
        if self.holders.is_empty() {
            return;
        }
        let value = self.value_loans(r, st);
        let Some(f) = st else {
            return;
        };
        match &l.kind {
            ExprKind::Local(h) if self.holders.contains(h) => {
                f.loans.insert(*h, value);
            }
            _ => {
                if let Some((h, _)) = place_path(l)
                    && self.holders.contains(&h)
                {
                    f.loans.entry(h).or_default().extend(value);
                }
            }
        }
    }

    fn live_after(&self, node: &Expr) -> Option<&BTreeSet<LocalId>> {
        self.live.get(&(node as *const Expr))
    }

    /// Check an access of the place `e`, done by the expression `node`,
    /// against the borrows live after it.
    pub(super) fn access(&mut self, e: &Expr, kind: Access, node: &Expr, st: &State) {
        let Some(f) = st else {
            return;
        };
        let Some((local, path)) = place_path(e) else {
            return;
        };
        if self.generated(local) {
            return;
        }
        let conflicts = |l: &Loan| {
            l.local == local && (l.mutable || kind.mutable()) && overlaps(&l.path, &path)
        };
        let mut hit = self.temps.iter().find(|l| conflicts(l)).cloned();
        if hit.is_none()
            && let Some(live) = self.live_after(node)
        {
            hit = f
                .loans
                .iter()
                .filter(|(h, _)| live.contains(h) && **h != local)
                .flat_map(|(_, ls)| ls.iter())
                .find(|l| conflicts(l))
                .cloned();
        }
        if let Some(l) = hit {
            self.report_conflict(e, &path, kind, &l, node.span);
        }
    }

    fn report_conflict(&mut self, e: &Expr, path: &[Proj], kind: Access, l: &Loan, span: Span) {
        let mut name = self.name(l.local).to_string();
        let mut ty = self.body.local(l.local).ty.clone();
        for p in path {
            match p {
                Proj::Field(i) => match self.field_of(&ty, *i) {
                    Some((n, t)) => {
                        name = format!("{name}.{n}");
                        ty = t;
                    }
                    None => name = format!("{name}.{i}"),
                },
                Proj::Deref => {
                    name = format!("*{name}");
                    if let Ty::Ref(_, t) = ty {
                        ty = *t;
                    }
                }
            }
        }
        let held = if l.mutable { "mutable" } else { "immutable" };
        let msg = match kind {
            Access::Borrow(true) if l.mutable => {
                format!("cannot borrow `{name}` as mutable more than once at a time")
            }
            Access::Borrow(true) => {
                format!(
                    "cannot borrow `{name}` as mutable because it is also borrowed as immutable"
                )
            }
            Access::Borrow(false) => {
                format!(
                    "cannot borrow `{name}` as immutable because it is also borrowed as mutable"
                )
            }
            Access::Read => format!("cannot use `{name}` because it was mutably borrowed"),
            Access::Assign => format!("cannot assign to `{name}` because it is borrowed"),
            Access::Move => format!("cannot move out of `{name}` because it is borrowed"),
        };
        let at = if span == Span::default() {
            e.span
        } else {
            span
        };
        let d = Diagnostic::error(codes::BORROW_CONFLICT, at, msg).note(format!(
            "the {held} borrow taken at {}:{} is used later",
            l.span.line, l.span.col
        ));
        self.report(at, "borrow", d);
    }

    /// Evaluate the arguments of a call: a borrow an argument takes, or a
    /// value holding borrows, lasts until the call returns. A receiver the
    /// lowering borrows mutably is shared until the call (two-phase).
    pub(super) fn call_borrows(
        &mut self,
        call: &Expr,
        args: &[Expr],
        eval: &mut dyn FnMut(&mut Self, usize, &mut State),
        st: &mut State,
    ) {
        let base = self.temps.len();
        let mut two_phase = None;
        for (i, a) in args.iter().enumerate() {
            match &a.kind {
                ExprKind::Ref(true, inner) if i == 0 && a.span == inner.span => {
                    self.access(inner, Access::Borrow(false), a, st);
                    self.read_moves(inner, st);
                    let loans = self.place_loans(inner, false, a.span, st);
                    two_phase = Some(self.temps.len()..self.temps.len() + loans.len());
                    self.temps.extend(loans);
                }
                _ => {
                    eval(self, i, st);
                    let loans = self.value_loans(a, st);
                    self.temps.extend(loans);
                }
            }
        }
        if let Some(r) = two_phase
            && let ExprKind::Ref(_, inner) = &args[0].kind
        {
            self.temps.drain(r);
            self.access(inner, Access::Borrow(true), call, st);
        }
        self.temps.truncate(base);
    }
}

fn has_mut_ref(ty: &Ty) -> bool {
    match ty {
        Ty::Ref(m, t) => *m || has_mut_ref(t),
        Ty::Option(t)
        | Ty::Vec(t)
        | Ty::Cow(t)
        | Ty::Signal(t)
        | Ty::ModelList(t, _)
        | Ty::ModelSet(t, _)
        | Ty::Array(t, _)
        | Ty::Slice(t) => has_mut_ref(t),
        Ty::ModelMap(k, v, _) => has_mut_ref(k) || has_mut_ref(v),
        Ty::Tuple(ts) => ts.iter().any(has_mut_ref),
        _ => false,
    }
}

/// The locals a pattern binds, with their `ref` / `ref mut` mode.
fn binding_modes(pat: &Pat, out: &mut Vec<(LocalId, Option<bool>)>) {
    match &pat.kind {
        PatKind::Binding { local, by_ref, sub } => {
            out.push((*local, *by_ref));
            if let Some(s) = sub {
                binding_modes(s, out);
            }
        }
        PatKind::Tuple(ps) | PatKind::Or(ps) => ps.iter().for_each(|p| binding_modes(p, out)),
        PatKind::Adt { fields, .. } => fields.iter().for_each(|(_, p)| binding_modes(p, out)),
        PatKind::LangVariant { value: Some(p), .. } | PatKind::Deref(p) => binding_modes(p, out),
        PatKind::Slice {
            prefix,
            rest,
            suffix,
        } => prefix
            .iter()
            .chain(suffix)
            .chain(rest.as_deref())
            .for_each(|p| binding_modes(p, out)),
        _ => {}
    }
}

/// The borrows each local holds.
pub(super) type LoanMap = BTreeMap<LocalId, Loans>;
