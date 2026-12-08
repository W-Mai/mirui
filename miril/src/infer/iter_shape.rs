//! Iterators that leave the expression that builds them: returned from a
//! function (`fn sparks(&self) -> impl Iterator<Item = ..> + '_`) or bound
//! with `let` and consumed later.
//!
//! The chain is not expanded where it is built. Its state is evaluated
//! there into one value, as Rust evaluates the source and the adapters'
//! closures when the chain is built: the source (a borrowed or owned
//! sequence, or a range), each adapter's closure as a closure value, each
//! count (`take(n)`), and a marker that makes the value move like an
//! iterator. [`IterShape`] records the layout, which is the compiler's own
//! and never a type users name. Where the value is consumed (`for`, an
//! adapter chain ending in a terminal) the usual fused loop runs over its
//! source and calls its closures element by element, so evaluation stays
//! lazy and in Rust's order, and nothing is allocated. The callee's names
//! were resolved in the callee; the consuming site only names the value.
//!
//! A shape value may be consumed, bound with `let` and consumed later in
//! the same function, or returned again; any other use is an error.

use std::collections::{HashMap, HashSet};

use syn::ext::IdentExt;

use super::Cx;
use super::expr::{FnCx, err_expr, mk};
use super::iter::{Call, SourceKind, split_chain};
use crate::diag::{Diagnostic, Span, codes};
use crate::hir::ItemNode;
use crate::thir::*;

/// The layout of an iterator value: component 0 is the source, then the
/// components of each stage in order, then the marker.
#[derive(Clone, Debug)]
pub(crate) struct IterShape {
    pub source: ShapeSource,
    pub rev: bool,
    pub stages: Vec<ShapeStage>,
}

#[derive(Clone, Debug)]
pub(crate) enum ShapeSource {
    /// A range value.
    Range,
    /// A reference to an array, slice or `Vec`: its elements by reference.
    SeqRef { mutable: bool },
    /// An array or `Vec`: its elements by value.
    SeqVal,
    /// Another iterator value, with these adapters after it.
    Nested(Box<IterShape>),
    /// `drain(range)`: `(&mut Vec<T>, start, end)`, its elements by value.
    Drain,
}

#[derive(Clone, Debug)]
pub(crate) struct ShapeStage {
    pub name: String,
    /// Component index of the stage's closure or count.
    pub component: Option<usize>,
}

/// Uses of iterator values in a body: each must be consumed, bound or
/// returned (claimed) by the end of the body.
#[derive(Default)]
pub(crate) struct ShapeUses {
    uses: Vec<(Span, IterShape, bool)>,
    pub locals: HashMap<LocalId, IterShape>,
}

impl IterShape {
    fn components(&self) -> usize {
        1 + self.stages.iter().filter(|s| s.component.is_some()).count() + 1
    }
}

impl Cx<'_> {
    /// Names of the functions whose return type is `impl Iterator`.
    pub(crate) fn iterator_fn_names(&mut self) -> &HashSet<String> {
        if self.opaque.iter_names.is_none() {
            let mut names = HashSet::new();
            for id in self.krate.ids() {
                let def = self.krate.def(id);
                if let ItemNode::Fn { sig, .. } = &def.node
                    && let syn::ReturnType::Type(_, t) = &sig.output
                    && super::opaque::return_impl_trait(t).is_some_and(is_iterator_bound)
                {
                    names.insert(def.name.clone());
                }
            }
            self.opaque.iter_names = Some(names);
        }
        self.opaque.iter_names.as_ref().expect("set")
    }
}

/// Whether an `impl Trait` names an iterator trait.
pub(crate) fn is_iterator_bound(it: &syn::TypeImplTrait) -> bool {
    it.bounds.iter().any(|b| {
        matches!(b, syn::TypeParamBound::Trait(tb)
        if tb.path.segments.last().is_some_and(|s| matches!(
            s.ident.to_string().as_str(),
            "Iterator" | "DoubleEndedIterator" | "ExactSizeIterator" | "IntoIterator"
        )))
    })
}

/// The `Item = T` of an iterator bound.
pub(crate) fn item_binding(it: &syn::TypeImplTrait) -> Option<&syn::Type> {
    it.bounds.iter().find_map(|b| {
        let syn::TypeParamBound::Trait(tb) = b else {
            return None;
        };
        let seg = tb.path.segments.last()?;
        let syn::PathArguments::AngleBracketed(a) = &seg.arguments else {
            return None;
        };
        a.args.iter().find_map(|g| match g {
            syn::GenericArgument::AssocType(at) if at.ident == "Item" => Some(&at.ty),
            _ => None,
        })
    })
}

fn leak(e: syn::Expr) -> &'static syn::Expr {
    Box::leak(Box::new(e))
}

const USE_MSG: &str = "an iterator value can only be consumed (`for`, or adapters ending in a terminal such as `sum` or `collect`), bound with `let` and consumed later in the same function, or returned";

impl FnCx<'_, '_> {
    /// Note a call of `item` at `span`, when it returns an iterator value.
    pub(crate) fn note_iterator_call(
        &mut self,
        item: crate::hir::DefId,
        self_ty: Option<&Ty>,
        span: Span,
    ) {
        if let Some(shape) = self.cx.opaque.shape_of(item, self_ty) {
            self.shape_uses.uses.push((span, shape, false));
        }
    }

    /// Note a read of `id` at `span`, when it holds an iterator value.
    pub(crate) fn note_iterator_local(&mut self, id: LocalId, span: Span) {
        if let Some(shape) = self.shape_uses.locals.get(&id).cloned() {
            self.shape_uses.uses.push((span, shape, false));
        }
    }

    /// The shape of the iterator value `v`, which a permitted use claims.
    fn claim_shape(&mut self, v: &Expr) -> Option<IterShape> {
        let entry = self
            .shape_uses
            .uses
            .iter_mut()
            .rev()
            .find(|(s, _, claimed)| *s == v.span && !claimed)?;
        entry.2 = true;
        Some(entry.1.clone())
    }

    /// Report M0311 and suppress instantiating a callee when an iterator value
    /// is passed as a call argument (preventing a follow-on internal error on
    /// the iterator's representation tuple).
    pub(crate) fn reject_unclaimed_iter_args(&mut self, args: &[Expr]) -> bool {
        let mut rejected = false;
        for arg in args {
            if self.claim_shape(arg).is_some() {
                self.push_diag(
                    Diagnostic::error(codes::UNBOUNDED_ITERATOR, arg.span, USE_MSG).help(
                        "consume it where it is used, or collect it first: `.collect::<Vec<_>>()`",
                    ),
                );
                rejected = true;
            }
        }
        rejected
    }

    /// Report the iterator values used where only consuming, binding or
    /// returning them is supported.
    pub(crate) fn report_unclaimed_iterators(&mut self) {
        let unclaimed: Vec<Span> = self
            .shape_uses
            .uses
            .iter()
            .filter(|(_, _, c)| !c)
            .map(|(s, _, _)| *s)
            .collect();
        for span in unclaimed {
            self.push_diag(
                Diagnostic::error(codes::UNBOUNDED_ITERATOR, span, USE_MSG).help(
                    "consume it where it is used, or collect it first: `.collect::<Vec<_>>()`",
                ),
            );
        }
        self.shape_uses.uses.retain(|(_, _, c)| *c);
    }

    /// Whether `e` may name an iterator value: a local holding one, or a
    /// call of a function returning one.
    fn may_be_shaped(&mut self, e: &syn::Expr) -> bool {
        match e {
            syn::Expr::Paren(p) => self.may_be_shaped(&p.expr),
            syn::Expr::Group(g) => self.may_be_shaped(&g.expr),
            syn::Expr::Path(p) if p.qself.is_none() && p.path.segments.len() == 1 => {
                let name = p.path.segments[0].ident.unraw().to_string();
                self.lookup_local(&name)
                    .is_some_and(|id| self.shape_uses.locals.contains_key(&id))
            }
            syn::Expr::Call(c) => match &*c.func {
                syn::Expr::Path(p) => p.path.segments.last().is_some_and(|s| {
                    let n = s.ident.unraw().to_string();
                    self.cx.iterator_fn_names().contains(&n)
                }),
                _ => false,
            },
            syn::Expr::MethodCall(m) => {
                let n = m.method.unraw().to_string();
                self.cx.iterator_fn_names().contains(&n)
            }
            _ => false,
        }
    }

    /// Lower `e` when it may name an iterator value: `Some(Ok)` with its
    /// shape, `Some(Err(v))` when it turned out not to be one.
    pub(super) fn shaped_base(&mut self, e: &syn::Expr) -> Option<Result<(Expr, IterShape), Expr>> {
        if !self.may_be_shaped(e) {
            return None;
        }
        let v = self.expr(e, None);
        Some(match self.claim_shape(&v) {
            Some(shape) => Ok((v, shape)),
            None => Err(v),
        })
    }

    /// The source and stages a consuming chain runs for the iterator value
    /// bound to `acc` (a generated local, or a component of one).
    pub(super) fn shape_parts(
        &mut self,
        shape: &IterShape,
        acc: &syn::Expr,
        sp: proc_macro2::Span,
    ) -> (SourceKind, &'static syn::Expr, bool, Vec<Call<'static>>) {
        let field = |k: usize| -> syn::Expr {
            let k = syn::Index::from(k);
            syn::parse_quote_spanned!(sp=> #acc.#k)
        };
        let (kind, base, rev, mut stages) = match &shape.source {
            ShapeSource::Range | ShapeSource::SeqVal => {
                (SourceKind::SeqVal, leak(field(0)), shape.rev, Vec::new())
            }
            ShapeSource::SeqRef { mutable } => (
                SourceKind::SeqRef { mutable: *mutable },
                leak(field(0)),
                shape.rev,
                Vec::new(),
            ),
            ShapeSource::Nested(inner) => {
                let (k, b, r, s) = self.shape_parts(inner, &field(0), sp);
                (k, b, r || shape.rev, s)
            }
            ShapeSource::Drain => (
                SourceKind::DrainParts,
                leak(field(0)),
                shape.rev,
                Vec::new(),
            ),
        };
        for st in &shape.stages {
            let args = match st.component {
                None => Vec::new(),
                Some(k) if matches!(st.name.as_str(), "take" | "skip" | "step_by") => {
                    vec![leak(field(k))]
                }
                Some(k) => {
                    let f = field(k);
                    vec![leak(
                        syn::parse_quote_spanned!(sp=> |__mir_p| (#f)(__mir_p)),
                    )]
                }
            };
            stages.push(Call {
                name: st.name.clone(),
                args,
                turbofish: None,
                span: sp,
            });
        }
        (kind, base, rev, stages)
    }

    /// Lower `e`, an iterator chain or a value naming one, into an iterator
    /// value. `returning`: the value leaves the function, so it must not
    /// borrow the function's own locals.
    pub(crate) fn shape_value(
        &mut self,
        e: &syn::Expr,
        returning: bool,
        span: Span,
    ) -> Option<(Expr, IterShape)> {
        if let Some(r) = self.shaped_base(e) {
            return match r {
                Ok(found) => Some(found),
                Err(v) => {
                    if !v.ty.contains_error() {
                        self.error(
                            codes::UNBOUNDED_ITERATOR,
                            span,
                            "this value is not an iterator",
                        );
                    }
                    None
                }
            };
        }
        let (base, calls) = split_chain(e);
        let mut calls = calls.into_iter().peekable();
        let mut comps: Vec<Expr> = Vec::new();
        let (source, mut item) = if let Some(r) = self.shaped_base(base) {
            let (v, inner) = match r {
                Ok(x) => x,
                Err(v) => {
                    if !v.ty.contains_error() {
                        self.error(
                            codes::UNBOUNDED_ITERATOR,
                            span,
                            "this value is not an iterator",
                        );
                    }
                    return None;
                }
            };
            let item = self.shape_item(&v.ty, &inner);
            comps.push(v);
            (ShapeSource::Nested(Box::new(inner)), item)
        } else if let syn::Expr::Range(r) = base {
            if r.end.is_none() || r.start.is_none() {
                self.error(
                    codes::UNBOUNDED_ITERATOR,
                    span,
                    "an unbounded range cannot be kept as an iterator value",
                );
                return None;
            }
            let v = self.expr(base, None);
            let item = match self.shallow(&v.ty) {
                Ty::Range(t, _) => *t,
                _ => Ty::Error,
            };
            comps.push(v);
            (ShapeSource::Range, item)
        } else if let Some(drain) = calls.next_if(|c| c.name == "drain") {
            // The vector and the checked range, as `drain` evaluates them
            // when the chain is built; the elements move out where the
            // chain is consumed.
            let [syn::Expr::Range(range)] = &drain.args[..] else {
                self.error(
                    codes::UNSUPPORTED_EXPR,
                    span,
                    "`drain` takes a range written in place, such as `a..b` or `..`",
                );
                return None;
            };
            let start = match &range.start {
                Some(e) => quote::quote!(#e),
                None => quote::quote!(0),
            };
            let end = match (&range.end, &range.limits) {
                (Some(e), syn::RangeLimits::Closed(_)) => quote::quote!((#e) + 1),
                (Some(e), _) => quote::quote!(#e),
                (None, _) => quote::quote!(__mir_v.len()),
            };
            let parts: syn::Expr = syn::parse_quote!({
                let __mir_v = &mut #base;
                let __mir_lo: usize = #start;
                let __mir_hi: usize = #end;
                if __mir_lo > __mir_hi || __mir_hi > __mir_v.len() {
                    panic!("range end index {} out of range for slice of length {}", __mir_hi, __mir_v.len());
                }
                (__mir_v, __mir_lo, __mir_hi)
            });
            let v = self.expr(&parts, None);
            let elem = match self.shallow(&v.ty) {
                Ty::Tuple(ts) => match self.shallow(&ts[0]) {
                    Ty::Ref(_, inner) => self.seq_elem(&inner),
                    _ => Ty::Error,
                },
                _ => Ty::Error,
            };
            comps.push(v);
            (ShapeSource::Drain, elem)
        } else {
            let src =
                calls.next_if(|c| matches!(c.name.as_str(), "iter" | "iter_mut" | "into_iter"));
            let Some(src) = src else {
                self.error(
                    codes::UNBOUNDED_ITERATOR,
                    span,
                    "only chains over a range, an array, a slice, a `Vec` or an `Option` (`iter`, `iter_mut`, `into_iter`, `drain`) can be kept as iterator values",
                );
                return None;
            };
            let by_ref = src.name != "into_iter";
            let mutable = src.name == "iter_mut";
            if returning && by_ref && !self.borrows_from_caller(base) {
                self.push_diag(
                    Diagnostic::error(
                        codes::RETURN_LOCAL_REF,
                        span,
                        "cannot return an iterator borrowing data owned by the current function",
                    )
                    .help("iterate over a reference parameter (`&self`, `&[T]`) or a constant, or move the data in with `into_iter()`"),
                );
                return None;
            }
            let mut v = self.expr(base, None);
            if by_ref {
                // `xs.iter()` on `xs: &[T]` borrows what `xs` points to,
                // not the local `xs`.
                while let Ty::Ref(_, inner) = self.shallow(&v.ty)
                    && matches!(self.shallow(&inner), Ty::Ref(..))
                {
                    v = mk(ExprKind::Deref(Box::new(v)), *inner, span);
                }
                v = match self.shallow(&v.ty) {
                    Ty::Ref(m, _) => {
                        if mutable && !m {
                            self.error(
                                codes::TYPE_MISMATCH,
                                span,
                                "`iter_mut` needs a mutable reference",
                            );
                        }
                        v
                    }
                    _ => self.autoref(v, mutable),
                };
            }
            let (source, item) = match self.shallow(&v.ty) {
                Ty::Ref(m, inner) => {
                    let elem = self.seq_elem(&inner);
                    let m = if by_ref { mutable } else { m };
                    (
                        ShapeSource::SeqRef { mutable: m },
                        Ty::Ref(m, Box::new(elem)),
                    )
                }
                Ty::Range(t, _) if !by_ref => (ShapeSource::Range, *t),
                t => {
                    let elem = self.seq_elem(&t);
                    (ShapeSource::SeqVal, elem)
                }
            };
            comps.push(v);
            (source, item)
        };
        let mut rev = false;
        let mut stages = Vec::new();
        for c in calls {
            if c.name == "rev" {
                if !stages.is_empty()
                    || matches!(source, ShapeSource::Nested(ref s) if !s.stages.is_empty())
                {
                    self.error(
                        codes::UNSUPPORTED_ITER_ADAPTER,
                        span,
                        "`.rev()` is only supported directly after the iterator source",
                    );
                    return None;
                }
                rev = true;
                continue;
            }
            let (comp, next) = self.shape_stage(&c, item, returning, span)?;
            item = next;
            let component = comp.map(|v| {
                comps.push(v);
                comps.len() - 1
            });
            stages.push(ShapeStage {
                name: c.name.clone(),
                component,
            });
        }
        let marker: syn::Expr = syn::parse_quote!(0u8..0u8);
        comps.push(self.expr(&marker, None));
        let shape = IterShape {
            source,
            rev,
            stages,
        };
        debug_assert_eq!(shape.components(), comps.len());
        let ty = Ty::Tuple(comps.iter().map(|c| c.ty.clone()).collect());
        let value = mk(ExprKind::Tuple(comps), ty, span);
        Some((value, shape))
    }

    /// Whether the place `e` borrows is reached through a reference
    /// parameter or names a constant, so a borrow of it may be returned.
    fn borrows_from_caller(&mut self, e: &syn::Expr) -> bool {
        let mut cur = e;
        loop {
            match cur {
                syn::Expr::Field(f) => cur = &f.base,
                syn::Expr::Index(i) => cur = &i.expr,
                syn::Expr::Paren(p) => cur = &p.expr,
                syn::Expr::Group(g) => cur = &g.expr,
                syn::Expr::Unary(u) if matches!(u.op, syn::UnOp::Deref(_)) => cur = &u.expr,
                syn::Expr::Path(p) => {
                    if p.qself.is_none() && p.path.segments.len() == 1 {
                        let name = p.path.segments[0].ident.unraw().to_string();
                        if let Some(id) = self.lookup_local(&name) {
                            return (id.0 as usize) < self.n_params
                                && matches!(
                                    self.shallow(&self.locals[id.0 as usize].ty.clone()),
                                    Ty::Ref(..)
                                );
                        }
                    }
                    // A constant or a static.
                    return true;
                }
                _ => return false,
            }
        }
    }

    /// The element type of a sequence type.
    fn seq_elem(&mut self, t: &Ty) -> Ty {
        match self.shallow(t) {
            Ty::Array(e, _)
            | Ty::Vec(e)
            | Ty::Cow(e)
            | Ty::Slice(e)
            | Ty::ArrayParam(e, _)
            | Ty::Option(e) => *e,
            Ty::Ref(_, inner) => self.seq_elem(&inner),
            Ty::Error => Ty::Error,
            other => {
                let shown = self.show(&other);
                self.error(
                    codes::UNSUPPORTED_ITER_ADAPTER,
                    Span::default(),
                    format!("`{shown}` is not an array, slice, `Vec` or `Option`"),
                );
                Ty::Error
            }
        }
    }

    /// The item type of the iterator value `ty` laid out as `shape`.
    fn shape_item(&mut self, ty: &Ty, shape: &IterShape) -> Ty {
        let Ty::Tuple(ts) = self.shallow(ty) else {
            return Ty::Error;
        };
        let mut item = match &shape.source {
            ShapeSource::Range => match self.shallow(&ts[0]) {
                Ty::Range(t, _) => *t,
                _ => Ty::Error,
            },
            ShapeSource::SeqRef { mutable } => {
                let e = self.seq_elem(&ts[0]);
                Ty::Ref(*mutable, Box::new(e))
            }
            ShapeSource::SeqVal => self.seq_elem(&ts[0]),
            ShapeSource::Nested(inner) => self.shape_item(&ts[0], inner),
            ShapeSource::Drain => match self.shallow(&ts[0]) {
                Ty::Tuple(parts) => match self.shallow(&parts[0]) {
                    Ty::Ref(_, inner) => self.seq_elem(&inner),
                    _ => Ty::Error,
                },
                _ => Ty::Error,
            },
        };
        for st in &shape.stages {
            let ret = st
                .component
                .and_then(|k| self.closure_parts(&ts[k]))
                .map(|(_, r)| r);
            item = match st.name.as_str() {
                "map" => ret.unwrap_or(Ty::Error),
                "filter_map" | "flat_map" | "map_while" => match ret.map(|r| self.shallow(&r)) {
                    Some(Ty::Option(t)) => *t,
                    _ => Ty::Error,
                },
                "flatten" => match self.shallow(&item) {
                    Ty::Option(t) => *t,
                    _ => Ty::Error,
                },
                "enumerate" => Ty::Tuple(vec![Ty::usize(), item]),
                "copied" | "cloned" => match self.shallow(&item) {
                    Ty::Ref(_, t) => *t,
                    _ => Ty::Error,
                },
                _ => item,
            };
        }
        item
    }

    /// The component a stage keeps (its closure or count) and the item
    /// type after it.
    fn shape_stage(
        &mut self,
        c: &Call<'_>,
        item: Ty,
        returning: bool,
        span: Span,
    ) -> Option<(Option<Expr>, Ty)> {
        let by_ref = Ty::Ref(false, Box::new(item.clone()));
        let (param, ret, next) = match c.name.as_str() {
            "map" => {
                let r = self.vars.general();
                (item, r.clone(), r)
            }
            "filter" | "take_while" | "skip_while" => (by_ref, Ty::Bool, item),
            "inspect" => (by_ref, Ty::Unit, item),
            "filter_map" | "flat_map" | "map_while" => {
                let u = self.vars.general();
                (item, Ty::Option(Box::new(u.clone())), u)
            }
            "flatten" => {
                let u = self.vars.general();
                if !self.vars.unify(&item, &Ty::Option(Box::new(u.clone()))) {
                    let shown = self.show(&item);
                    self.error(
                        codes::TYPE_MISMATCH,
                        span,
                        format!("`flatten` over `{shown}` items is not supported; the items must be options"),
                    );
                    return None;
                }
                return Some((None, u));
            }
            "enumerate" => return Some((None, Ty::Tuple(vec![Ty::usize(), item]))),
            "copied" | "cloned" => {
                let u = self.vars.general();
                self.vars.unify(&item, &Ty::Ref(false, Box::new(u.clone())));
                return Some((None, u));
            }
            "take" | "skip" | "step_by" => {
                let Some(n) = c.args.first() else {
                    self.error(
                        codes::WRONG_ARG_COUNT,
                        span,
                        format!("`{}` takes 1 argument", c.name),
                    );
                    return None;
                };
                let v = self.expr_coerce(n, &Ty::usize());
                return Some((Some(v), item));
            }
            other => {
                self.error(
                    codes::UNSUPPORTED_ITER_ADAPTER,
                    span,
                    format!("`.{other}()` is not supported in an iterator value"),
                );
                return None;
            }
        };
        let Some(f) = c.args.first() else {
            self.error(
                codes::WRONG_ARG_COUNT,
                span,
                format!("`{}` takes a closure", c.name),
            );
            return None;
        };
        let closure: syn::ExprClosure = match f {
            syn::Expr::Closure(cl) => (*cl).clone(),
            other => syn::parse_quote!(|__mir_a| (#other)(__mir_a)),
        };
        let expected = self.closure_ty(vec![param], ret)?;
        self.last_closure = None;
        let v = self.closure_value(&closure, Some(&expected));
        if returning && let Some((moves, captures)) = self.last_closure.take() {
            if !moves && !captures.is_empty() {
                self.push_diag(
                    Diagnostic::error(
                        codes::ESCAPING_CLOSURE,
                        self.span(f),
                        "closure may outlive the current function, but it borrows its locals",
                    )
                    .help("add `move` to the closure so it owns what it captures"),
                );
                return Some((Some(err_expr(span)), next));
            }
            let local_ref = captures.iter().any(|id| {
                let t = self.locals[id.0 as usize].ty.clone();
                (id.0 as usize) >= self.n_params
                    && super::borrows::may_borrow(&self.vars.resolve(&t, &mut false))
            });
            if local_ref {
                self.push_diag(
                    Diagnostic::error(
                        codes::RETURN_LOCAL_REF,
                        self.span(f),
                        "cannot return a closure holding a reference to data owned by the current function",
                    )
                    .help("capture the values themselves, or references the function was given"),
                );
                return Some((Some(err_expr(span)), next));
            }
        }
        Some((Some(v), next))
    }
}

/// Whether `e` builds an iterator without consuming it: a source call or
/// a range followed by adapters, or a source call alone.
fn is_value_chain(e: &syn::Expr) -> bool {
    let (base, calls) = split_chain(e);
    let Some(last) = calls.last() else {
        return false;
    };
    if calls.len() == 1 && matches!(last.name.as_str(), "values" | "entries") {
        return false;
    }
    let outer_ok = super::iter::ADAPTERS.contains(&last.name.as_str())
        || super::iter::SOURCES.contains(&last.name.as_str());
    let inner_ok = calls
        .first()
        .is_some_and(|c| super::iter::SOURCES.contains(&c.name.as_str()))
        || matches!(base, syn::Expr::Range(_));
    outer_ok && inner_ok
}

impl FnCx<'_, '_> {
    /// `let it = <iterator>;`: the local holds the iterator value. `None`
    /// when the initialiser is no iterator.
    pub(crate) fn iterator_let(
        &mut self,
        local: &syn::Local,
        pat: &syn::Pat,
        ty: &Ty,
        span: Span,
    ) -> Option<Stmt> {
        let init = &local.init.as_ref()?.expr;
        let shaped = self.may_be_shaped(init);
        if !shaped && !is_value_chain(init) {
            return None;
        }
        let (value, shape) = if shaped && !is_value_chain(init) {
            let v = self.expr(init, Some(ty));
            match self.claim_shape(&v) {
                Some(shape) => (v, Some(shape)),
                None => (self.coerce(v, ty), None),
            }
        } else {
            match self.shape_value(init, false, span) {
                Some((v, shape)) => (v, Some(shape)),
                None => (err_expr(span), None),
            }
        };
        if shape.is_some()
            && !matches!(pat, syn::Pat::Ident(pi) if pi.by_ref.is_none() && pi.subpat.is_none())
        {
            self.error(
                codes::UNBOUNDED_ITERATOR,
                span,
                "an iterator value can only be bound to a name",
            );
        }
        if shape.is_some() || value.ty.contains_error() {
            self.vars.unify(ty, &value.ty);
        }
        let first = self.locals.len();
        let p = self.pat(pat, ty);
        self.check_irrefutable(&p);
        if let Some(shape) = shape {
            for i in first..self.locals.len() {
                self.shape_uses
                    .locals
                    .insert(LocalId(i as u32), shape.clone());
            }
        }
        Some(Stmt::Let {
            pat: p,
            init: Some(value),
            otherwise: None,
            span,
        })
    }

    /// The tail of a function returning `impl Iterator`: its iterator
    /// value, whose layout the function's callers use.
    pub(crate) fn iterator_return(&mut self, e: &syn::Expr, span: Span) -> Expr {
        let Some((v, shape)) = self.shape_value(e, true, span) else {
            return err_expr(span);
        };
        if let Some(Some(want)) = self.iter_ret.clone() {
            let got = self.shape_item(&v.ty, &shape);
            if !self.vars.unify(&want, &got) {
                let (w, g) = (self.show(&want), self.show(&got));
                self.error(
                    codes::TYPE_MISMATCH,
                    span,
                    format!("expected an iterator of `{w}`, found one of `{g}`"),
                );
            }
        }
        self.cx.opaque.shape_out = Some(shape);
        v
    }
}
