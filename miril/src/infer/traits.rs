//! Traits: bounds, impl selection, associated types, and the check of
//! generic definitions against their bounds.
//!
//! Generic code is compiled by monomorphization (see [`super::mono`]), but it
//! is type-checked as rustc does it:
//!
//! * once at its definition, with each type parameter a [`Ty::Opaque`]
//!   placeholder that offers only what its bounds (and their supertraits)
//!   provide, so a body using an operation the bounds lack is rejected even
//!   when every instance would work; the instances of a definition that
//!   failed report nothing more;
//! * at each use, where the concrete arguments must satisfy the bounds.
//!
//! The check of a definition lowers its body like an instance and then
//! discards it, together with every instance it requested.

use std::collections::HashSet;

use crate::diag::{Diagnostic, FileId, Span, codes};
use crate::hir::{DefId, DefKind, ItemNode};
use crate::resolve_names::{Ns, Res, path_segments};
use crate::thir::{BinOp, Callee, Expr, ExprKind, Ty};

use super::expr::{FnCx, ValueTarget, err_expr, mk};
use super::mono::{own_generics, subst};
use super::{Cx, FnSig};

/// Length of a `[T; N]` whose `N` is a const parameter while its
/// definition is checked.
const SAMPLE_LEN: i128 = 4096;

/// Nesting limit of impl selection (`impl<T: A> B for Vec<T>` chains).
const MAX_DEPTH: u32 = 24;

/// A trait with its generic arguments: `Add<i32>`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TraitRef {
    pub def: DefId,
    pub args: Vec<Ty>,
}

/// `ty: Trait<args, Assoc = T>`.
#[derive(Clone, Debug)]
pub(crate) struct Pred {
    pub ty: Ty,
    pub tr: TraitRef,
    pub assoc: Vec<(String, Ty)>,
}

impl Pred {
    fn subst(&self, args: &[Ty]) -> Pred {
        Pred {
            ty: subst(&self.ty, args),
            tr: TraitRef {
                def: self.tr.def,
                args: self.tr.args.iter().map(|t| subst(t, args)).collect(),
            },
            assoc: self
                .assoc
                .iter()
                .map(|(n, t)| (n.clone(), subst(t, args)))
                .collect(),
        }
    }
}

/// A written bound, lowered.
enum Bound {
    Trait(TraitRef, Vec<(String, Ty)>),
    /// `?Sized`, `Sized`, `Send`, `Sync`, lifetimes: nothing to check.
    Ignored,
    /// A trait this front end does not know (`Display`, `Into<T>`, ...):
    /// the item is checked per instance only.
    Unknown,
}

/// How a bound holds.
#[derive(Clone, Debug)]
pub(crate) enum Source {
    /// Assumed by the definition being checked.
    Env(Pred),
    /// Built into the language (`i32: Copy`, `Option<T>: PartialEq`).
    Builtin,
    /// An impl, at its generic arguments.
    Impl(DefId, Vec<Ty>),
}

#[derive(Default)]
pub(crate) struct TraitState {
    /// Name of each placeholder ([`Ty::Opaque`]).
    opaques: Vec<String>,
    /// Bounds assumed while a definition is checked, supertraits included.
    env: Vec<Pred>,
    /// Placeholders standing for projections (`<T as Add>::Output`).
    projections: Vec<(Ty, DefId, String, Ty)>,
    /// Definitions whose check failed: their instances report nothing more.
    failed: HashSet<DefId>,
    /// Predicates of items, over their generic parameters ([`Ty::Param`];
    /// `Self` of a trait item is the parameter after the item's own);
    /// `None` when a bound names a trait this front end does not know.
    preds: std::collections::HashMap<DefId, Option<Vec<Pred>>>,
    /// The trait reference of each trait impl, over the impl's parameters.
    impl_refs: std::collections::HashMap<DefId, Option<TraitRef>>,
    depth: u32,
}

/// Instances, constants and queue entries before a definition check.
struct Mark {
    fns: usize,
    consts: Vec<DefId>,
    const_defs: usize,
}

/// A trait impl being checked against its trait, its parameters
/// placeholders.
struct ImplCx {
    impl_def: DefId,
    iargs: Vec<Ty>,
    self_ty: Ty,
    tr: TraitRef,
    /// The impl's bounds over the placeholders.
    impl_env: Vec<Pred>,
    /// `false` when a bound of the impl names a trait this front end does
    /// not know.
    known: bool,
}

fn kind_name(k: DefKind) -> &'static str {
    match k {
        DefKind::Fn => "a method",
        DefKind::Const => "an associated const",
        DefKind::AssocTy => "an associated type",
        _ => "an item",
    }
}

/// `pattern` (over [`Ty::Param`]s bound in `binds`) matches `ty`;
/// inference variables and errors in `ty` match anything.
fn match_ty(pattern: &Ty, ty: &Ty, binds: &mut [Option<Ty>]) -> bool {
    match (pattern, ty) {
        (Ty::Param(i), _) => {
            let Some(slot) = binds.get_mut(*i as usize) else {
                return false;
            };
            match slot {
                None => {
                    *slot = Some(ty.clone());
                    true
                }
                Some(b) => b == ty || b.contains_infer() || ty.contains_infer(),
            }
        }
        (_, Ty::Infer(_) | Ty::Error) => true,
        (Ty::Generic(a, xs), Ty::Generic(b, ys)) => {
            a == b && xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| match_ty(x, y, binds))
        }
        (Ty::Tuple(xs), Ty::Tuple(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| match_ty(x, y, binds))
        }
        (Ty::Array(x, n), Ty::Array(y, m)) => n == m && match_ty(x, y, binds),
        (Ty::ArrayParam(x, n), Ty::Array(y, m)) => {
            match_ty(x, y, binds) && match_ty(n, &Ty::ConstArg(i128::from(*m)), binds)
        }
        (Ty::ArrayParam(x, n), Ty::ArrayParam(y, m)) => {
            match_ty(x, y, binds) && match_ty(n, m, binds)
        }
        (Ty::Ref(m1, x), Ty::Ref(m2, y)) => m1 == m2 && match_ty(x, y, binds),
        (Ty::Slice(x), Ty::Slice(y))
        | (Ty::Option(x), Ty::Option(y))
        | (Ty::Vec(x), Ty::Vec(y))
        | (Ty::Cow(x), Ty::Cow(y))
        | (Ty::Signal(x), Ty::Signal(y)) => match_ty(x, y, binds),
        (Ty::ModelList(x, h1), Ty::ModelList(y, h2)) => h1 == h2 && match_ty(x, y, binds),
        (Ty::ModelMap(k1, v1, h1), Ty::ModelMap(k2, v2, h2)) => {
            h1 == h2 && match_ty(k1, k2, binds) && match_ty(v1, v2, binds)
        }
        (Ty::ModelSet(k1, h1), Ty::ModelSet(k2, h2)) => h1 == h2 && match_ty(k1, k2, binds),
        (Ty::Range(x, i), Ty::Range(y, j)) => i == j && match_ty(x, y, binds),
        (Ty::Result(a, b), Ty::Result(c, d)) => match_ty(a, c, binds) && match_ty(b, d, binds),
        (Ty::FnPtr(p1, r1), Ty::FnPtr(p2, r2)) => {
            p1.len() == p2.len()
                && p1.iter().zip(p2).all(|(x, y)| match_ty(x, y, binds))
                && match_ty(r1, r2, binds)
        }
        _ => pattern == ty,
    }
}

/// Types equal up to inference variables and errors.
fn same(a: &Ty, b: &Ty) -> bool {
    let mut none: [Option<Ty>; 0] = [];
    match_ty(a, b, &mut none) || match_ty(b, a, &mut none)
}

fn op_trait(lang: &str) -> Option<(&'static str, bool)> {
    // (base operator trait, is the compound-assignment form)
    Some(match lang {
        "Add" | "Sub" | "Mul" | "Div" | "Rem" => ("arith", false),
        "AddAssign" | "SubAssign" | "MulAssign" | "DivAssign" | "RemAssign" => ("arith", true),
        "BitAnd" | "BitOr" | "BitXor" => ("bit", false),
        "BitAndAssign" | "BitOrAssign" | "BitXorAssign" => ("bit", true),
        "Shl" | "Shr" => ("shift", false),
        "ShlAssign" | "ShrAssign" => ("shift", true),
        "Neg" => ("neg", false),
        "Not" => ("not", false),
        _ => return None,
    })
}

/// The operator trait and its method for a binary operator.
pub(crate) fn binop_trait(op: BinOp, assign: bool) -> Option<(&'static str, &'static str)> {
    use BinOp as B;
    Some(match (op, assign) {
        (B::Add, false) => ("Add", "add"),
        (B::Sub, false) => ("Sub", "sub"),
        (B::Mul, false) => ("Mul", "mul"),
        (B::Div, false) => ("Div", "div"),
        (B::Rem, false) => ("Rem", "rem"),
        (B::BitAnd, false) => ("BitAnd", "bitand"),
        (B::BitOr, false) => ("BitOr", "bitor"),
        (B::BitXor, false) => ("BitXor", "bitxor"),
        (B::Shl, false) => ("Shl", "shl"),
        (B::Shr, false) => ("Shr", "shr"),
        (B::Add, true) => ("AddAssign", "add_assign"),
        (B::Sub, true) => ("SubAssign", "sub_assign"),
        (B::Mul, true) => ("MulAssign", "mul_assign"),
        (B::Div, true) => ("DivAssign", "div_assign"),
        (B::Rem, true) => ("RemAssign", "rem_assign"),
        (B::BitAnd, true) => ("BitAndAssign", "bitand_assign"),
        (B::BitOr, true) => ("BitOrAssign", "bitor_assign"),
        (B::BitXor, true) => ("BitXorAssign", "bitxor_assign"),
        (B::Shl, true) => ("ShlAssign", "shl_assign"),
        (B::Shr, true) => ("ShrAssign", "shr_assign"),
        _ => return None,
    })
}

impl Cx<'_> {
    // ------------------------------------------------------------ placeholders

    fn new_opaque(&mut self, name: String) -> Ty {
        self.mono.traits.opaques.push(name);
        Ty::Opaque(self.mono.traits.opaques.len() as u32 - 1)
    }

    pub(crate) fn opaque_name(&self, i: u32) -> String {
        self.mono
            .traits
            .opaques
            .get(i as usize)
            .cloned()
            .unwrap_or_else(|| "_".into())
    }

    // ------------------------------------------------------------ bounds

    /// Lower the trait path of a bound on `self_ty`.
    fn lower_bound(
        &mut self,
        module: DefId,
        file: FileId,
        self_ty: &Ty,
        path: &syn::Path,
    ) -> Bound {
        let segs = path_segments(path);
        let Some(last) = segs.last() else {
            return Bound::Unknown;
        };
        if matches!(last.as_str(), "Sized" | "Send" | "Sync" | "Unpin") {
            return Bound::Ignored;
        }
        let tr = match self.res.resolve_segments(module, &segs, Ns::Type) {
            Some(pr) if pr.consumed == segs.len() => match pr.res {
                Res::Def(t) if self.krate.def(t).kind == DefKind::Trait => t,
                _ => return Bound::Unknown,
            },
            _ => return Bound::Unknown,
        };
        let mut args = Vec::new();
        let mut assoc = Vec::new();
        if let Some(seg) = path.segments.last()
            && let syn::PathArguments::AngleBracketed(a) = &seg.arguments
        {
            for arg in &a.args {
                match arg {
                    syn::GenericArgument::Type(t) => {
                        args.push(self.lower_ty(module, Some(self_ty), t, file, None))
                    }
                    syn::GenericArgument::AssocType(b) => assoc.push((
                        b.ident.to_string(),
                        self.lower_ty(module, Some(self_ty), &b.ty, file, None),
                    )),
                    syn::GenericArgument::Const(_) => args.push(self.const_generic_arg(
                        module,
                        Some(self_ty),
                        arg,
                        file,
                        Ty::usize(),
                        None,
                    )),
                    _ => {}
                }
            }
        }
        // Defaults (`trait Add<Rhs = Self>`).
        let tdef = self.krate.def(tr);
        if let Some(g) = own_generics(&tdef.node) {
            let defaults: Vec<Option<&syn::Type>> = g
                .params
                .iter()
                .filter_map(|p| match p {
                    syn::GenericParam::Type(t) => Some(t.default.as_ref()),
                    syn::GenericParam::Const(_) => Some(None),
                    syn::GenericParam::Lifetime(_) => None,
                })
                .collect();
            while args.len() < defaults.len() {
                let t = match defaults[args.len()] {
                    Some(d) => {
                        let mut scope = args.clone();
                        scope.resize(defaults.len(), Ty::Error);
                        self.with_generics(tr, &scope, |cx| {
                            cx.lower_ty(tdef.module, Some(self_ty), d, tdef.file, None)
                        })
                    }
                    None => Ty::Error,
                };
                args.push(t);
            }
        }
        Bound::Trait(TraitRef { def: tr, args }, assoc)
    }

    fn push_bounds<'b>(
        &mut self,
        module: DefId,
        file: FileId,
        ty: &Ty,
        bounds: impl IntoIterator<Item = &'b syn::TypeParamBound>,
        out: &mut Vec<Pred>,
    ) -> bool {
        let mut known = true;
        for b in bounds {
            let syn::TypeParamBound::Trait(tb) = b else {
                continue;
            };
            if !matches!(tb.modifier, syn::TraitBoundModifier::None) {
                continue;
            }
            match self.lower_bound(module, file, ty, &tb.path) {
                Bound::Trait(tr, assoc) => out.push(Pred {
                    ty: ty.clone(),
                    tr,
                    assoc,
                }),
                Bound::Ignored => {}
                Bound::Unknown => known = false,
            }
        }
        known
    }

    /// The predicates of `item` over its generic parameters (see
    /// [`TraitState::preds`]).
    pub(crate) fn predicates_of(&mut self, item: DefId) -> Option<Vec<Pred>> {
        if let Some(p) = self.mono.traits.preds.get(&item) {
            return p.clone();
        }
        // A bound naming the item itself sees no predicates yet.
        self.mono.traits.preds.insert(item, Some(Vec::new()));
        let krate = self.krate;
        let def = krate.def(item);
        let n = self.params_of(item).len() as u32;
        let parent = def.parent.map(|p| (p, krate.def(p)));
        let mut sources: Vec<&syn::Generics> = Vec::new();
        let mut self_tmpl: Option<Ty> = None;
        let mut implicit = None;
        match def.kind {
            DefKind::Fn | DefKind::Const | DefKind::AssocTy => {
                match parent {
                    Some((p, pdef)) if pdef.kind == DefKind::Impl => {
                        sources.extend(own_generics(&pdef.node));
                        self_tmpl = self.impl_self_ty(p);
                    }
                    Some((p, pdef)) if pdef.kind == DefKind::Trait => {
                        sources.extend(own_generics(&pdef.node));
                        self_tmpl = Some(Ty::Param(n));
                        let k = self.params_of(p).len() as u32;
                        implicit = Some(Pred {
                            ty: Ty::Param(n),
                            tr: TraitRef {
                                def: p,
                                args: (0..k).map(Ty::Param).collect(),
                            },
                            assoc: Vec::new(),
                        });
                    }
                    _ => {}
                }
                if def.kind == DefKind::Fn {
                    sources.extend(own_generics(&def.node));
                }
            }
            DefKind::Impl => {
                sources.extend(own_generics(&def.node));
                self_tmpl = self.impl_self_ty(item);
            }
            DefKind::Trait => {
                sources.extend(own_generics(&def.node));
                self_tmpl = Some(Ty::Param(n));
            }
            _ => {}
        }
        let (module, file) = (def.module, def.file);
        let result = self.with_param_scope(item, |cx| {
            let mut out = Vec::new();
            let mut known = true;
            for g in sources {
                for p in g.type_params() {
                    let Some(ty) = cx.generic_param(&p.ident.to_string()) else {
                        continue;
                    };
                    known &= cx.push_bounds(module, file, &ty, &p.bounds, &mut out);
                }
                for w in g.where_clause.iter().flat_map(|w| &w.predicates) {
                    let syn::WherePredicate::Type(pt) = w else {
                        continue;
                    };
                    let ty = cx.lower_ty(module, self_tmpl.as_ref(), &pt.bounded_ty, file, None);
                    known &= cx.push_bounds(module, file, &ty, &pt.bounds, &mut out);
                }
            }
            out.extend(implicit);
            known.then_some(out)
        });
        self.mono.traits.preds.insert(item, result.clone());
        result
    }

    /// `(parameter, target)` of each `T: Into<Target>` bound written on the
    /// generics of fn `item`. `Into` is checked per instance only, but a
    /// numeric literal argument takes its type from the target's `From`
    /// impls first, as rustc infers.
    pub(crate) fn written_into_bounds(&mut self, item: DefId) -> Vec<(Ty, Ty)> {
        let krate = self.krate;
        let def = krate.def(item);
        if def.kind != DefKind::Fn {
            return Vec::new();
        }
        let Some(g) = own_generics(&def.node) else {
            return Vec::new();
        };
        let (module, file) = (def.module, def.file);
        self.with_param_scope(item, |cx| {
            let mut out = Vec::new();
            let written = g
                .type_params()
                .map(|p| (cx.generic_param(&p.ident.to_string()), &p.bounds))
                .collect::<Vec<_>>();
            let wheres = g
                .where_clause
                .iter()
                .flat_map(|w| &w.predicates)
                .filter_map(|w| match w {
                    syn::WherePredicate::Type(pt) => Some(pt),
                    _ => None,
                })
                .map(|pt| {
                    (
                        Some(cx.lower_ty(module, None, &pt.bounded_ty, file, None)),
                        &pt.bounds,
                    )
                })
                .collect::<Vec<_>>();
            for (ty, bounds) in written.into_iter().chain(wheres) {
                let Some(ty @ Ty::Param(_)) = ty else {
                    continue;
                };
                for b in bounds {
                    let syn::TypeParamBound::Trait(tb) = b else {
                        continue;
                    };
                    let Some(seg) = tb.path.segments.last() else {
                        continue;
                    };
                    if seg.ident != "Into" {
                        continue;
                    }
                    let syn::PathArguments::AngleBracketed(a) = &seg.arguments else {
                        continue;
                    };
                    if let [syn::GenericArgument::Type(t)] = a.args.iter().collect::<Vec<_>>()[..] {
                        let target = cx.lower_ty(module, None, t, file, None);
                        out.push((ty.clone(), target));
                    }
                }
            }
            out
        })
    }

    /// The supertraits of a bound, as bounds on the same type.
    fn supertraits(&mut self, p: &Pred) -> Vec<Pred> {
        let tdef = self.krate.def(p.tr.def);
        let ItemNode::Trait { supertraits, .. } = &tdef.node else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let args = p.tr.args.clone();
        self.with_generics(p.tr.def, &args, |cx| {
            cx.push_bounds(tdef.module, tdef.file, &p.ty, supertraits, &mut out);
        });
        out
    }

    /// `preds` with all their supertraits.
    fn elaborate(&mut self, preds: Vec<Pred>) -> Vec<Pred> {
        let mut out: Vec<Pred> = Vec::new();
        let mut todo = preds;
        while let Some(p) = todo.pop() {
            if out.iter().any(|q| q.ty == p.ty && q.tr == p.tr) {
                continue;
            }
            todo.extend(self.supertraits(&p));
            out.push(p);
        }
        out
    }

    /// The trait reference of a trait impl, over the impl's parameters.
    pub(crate) fn impl_trait_ref(&mut self, impl_def: DefId) -> Option<TraitRef> {
        if let Some(r) = self.mono.traits.impl_refs.get(&impl_def) {
            return r.clone();
        }
        let def = self.krate.def(impl_def);
        let ItemNode::Impl {
            trait_path: Some(path),
            ..
        } = &def.node
        else {
            return None;
        };
        self.mono.traits.impl_refs.insert(impl_def, None);
        let self_tmpl = self.impl_self_ty(impl_def).unwrap_or(Ty::Error);
        let r = self.with_param_scope(impl_def, |cx| {
            match cx.lower_bound(def.module, def.file, &self_tmpl, path) {
                Bound::Trait(tr, _) => Some(tr),
                _ => None,
            }
        });
        self.mono.traits.impl_refs.insert(impl_def, r.clone());
        r
    }

    // ------------------------------------------------------------ solving

    /// How `ty: tr` holds, if it does.
    pub(crate) fn solve(&mut self, ty: &Ty, tr: &TraitRef) -> Option<Source> {
        if matches!(ty, Ty::Error | Ty::Infer(_)) {
            return Some(Source::Builtin);
        }
        if let Some(p) = self.env_pred(ty, tr) {
            return Some(Source::Env(p));
        }
        if let Some(holds) = self.builtin(ty, tr) {
            return holds.then_some(Source::Builtin);
        }
        if self.mono.traits.depth >= MAX_DEPTH {
            return None;
        }
        self.mono.traits.depth += 1;
        let found = self.solve_by_impl(ty, tr);
        self.mono.traits.depth -= 1;
        found
    }

    fn solve_by_impl(&mut self, ty: &Ty, tr: &TraitRef) -> Option<Source> {
        let candidates: Vec<(DefId, Ty)> = self
            .impls
            .iter()
            .filter(|i| i.trait_def == Some(tr.def))
            .map(|i| (i.def, i.self_ty.clone()))
            .collect();
        for (def, self_tmpl) in candidates {
            let n = self.params_of(def).len();
            let mut binds = vec![None; n];
            if !match_ty(&self_tmpl, ty, &mut binds) {
                continue;
            }
            let Some(iref) = self.impl_trait_ref(def) else {
                continue;
            };
            if !iref
                .args
                .iter()
                .zip(&tr.args)
                .all(|(p, t)| match_ty(p, t, &mut binds))
            {
                continue;
            }
            let args: Vec<Ty> = binds.into_iter().map(|b| b.unwrap_or(Ty::Error)).collect();
            let Some(preds) = self.predicates_of(def) else {
                return Some(Source::Impl(def, args));
            };
            if preds.iter().all(|p| {
                let p = p.subst(&args);
                self.solve(&p.ty, &p.tr).is_some()
            }) {
                return Some(Source::Impl(def, args));
            }
        }
        None
    }

    fn env_pred(&self, ty: &Ty, tr: &TraitRef) -> Option<Pred> {
        self.mono
            .traits
            .env
            .iter()
            .find(|p| {
                p.tr.def == tr.def
                    && p.ty == *ty
                    && p.tr.args.len() == tr.args.len()
                    && p.tr.args.iter().zip(&tr.args).all(|(a, b)| same(a, b))
            })
            .cloned()
    }

    /// Built-in impls: `Some(holds)` when the trait and type are decided by
    /// the language, `None` to look for impls.
    fn builtin(&mut self, ty: &Ty, tr: &TraitRef) -> Option<bool> {
        let lang = self.krate.def(tr.def).attrs.lang.clone()?;
        let lang = lang.as_str();
        if matches!(ty, Ty::Opaque(_)) {
            // A placeholder has only its bounds.
            return Some(false);
        }
        let rhs = tr.args.first().cloned().unwrap_or(Ty::Error);
        let numeric = matches!(ty, Ty::Int(_) | Ty::Float(_));
        let all = |cx: &mut Self, ts: &[Ty]| ts.iter().all(|t| cx.solve(t, tr).is_some());
        if let Some((kind, _)) = op_trait(lang) {
            let same_rhs = same(&rhs, ty);
            return match ty {
                Ty::Adt(_) | Ty::Generic(..) => None,
                Ty::Extern(_) => Some(kind == "arith" && same_rhs || kind == "neg"),
                Ty::String => Some(lang == "Add" || lang == "AddAssign")
                    .map(|ok| ok && same(&rhs, &Ty::Ref(false, Box::new(Ty::Str)))),
                _ => Some(match kind {
                    "arith" => numeric && same_rhs,
                    "bit" => matches!(ty, Ty::Int(_) | Ty::Bool) && same_rhs,
                    "shift" => {
                        matches!(ty, Ty::Int(_))
                            && matches!(rhs, Ty::Int(_) | Ty::Infer(_) | Ty::Error)
                    }
                    "neg" => matches!(ty, Ty::Int(k) if k.signed()) || matches!(ty, Ty::Float(_)),
                    "not" => matches!(ty, Ty::Int(_) | Ty::Bool),
                    _ => false,
                }),
            };
        }
        let scalar = matches!(ty, Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Unit | Ty::Never);
        match lang {
            "Copy" | "Clone" => Some(match ty {
                Ty::Float(_) | Ty::FnPtr(..) | Ty::Ref(false, _) => true,
                _ if scalar => true,
                Ty::Tuple(ts) => all(self, ts),
                Ty::Array(t, _) | Ty::Option(t) => all(self, &[(**t).clone()]),
                Ty::Result(a, b) => all(self, &[(**a).clone(), (**b).clone()]),
                Ty::String | Ty::Vec(_) | Ty::Cow(_) | Ty::Signal(_) | Ty::Range(..)
                    if lang == "Clone" =>
                {
                    match ty {
                        Ty::Vec(t) | Ty::Cow(t) => all(self, &[(**t).clone()]),
                        _ => true,
                    }
                }
                Ty::Extern(x) => {
                    if lang == "Clone" {
                        self.is_copy(ty)
                            || x.desc.derives.contains(mirui_schema::api::Derives::CLONE)
                            || self.extern_method(x, "clone").is_some()
                    } else {
                        self.is_copy(ty)
                    }
                }
                Ty::ModelList(_, handle) | Ty::ModelMap(_, _, handle) | Ty::ModelSet(_, handle) => {
                    *handle
                }
                Ty::Adt(_) | Ty::Generic(..) => return None,
                _ => false,
            }),
            "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Hash" | "Debug" => Some(match ty {
                Ty::Float(_) => !matches!(lang, "Eq" | "Ord" | "Hash"),
                _ if scalar => true,
                Ty::Str | Ty::String => true,
                Ty::FnPtr(..) => matches!(lang, "PartialEq" | "Eq"),
                Ty::Ref(_, t)
                | Ty::Slice(t)
                | Ty::Vec(t)
                | Ty::Cow(t)
                | Ty::Option(t)
                | Ty::Array(t, _) => all(self, &[(**t).clone()]),
                Ty::Tuple(ts) => all(self, ts),
                Ty::Result(a, b) => all(self, &[(**a).clone(), (**b).clone()]),
                Ty::Extern(x) => {
                    lang == "Debug"
                        || x.desc
                            .derives
                            .contains(mirui_schema::api::Derives::PARTIAL_EQ)
                }
                Ty::Adt(_) | Ty::Generic(..) => return None,
                _ => false,
            }),
            "Default" => Some(match ty {
                Ty::Float(_) | Ty::String | Ty::Option(_) | Ty::Vec(_) | Ty::Cow(_) => true,
                Ty::ModelList(_, false) | Ty::ModelMap(_, _, false) | Ty::ModelSet(_, false) => {
                    true
                }
                Ty::Unit | Ty::Bool | Ty::Char | Ty::Int(_) => true,
                Ty::Tuple(ts) => all(self, ts),
                Ty::Array(t, _) => all(self, &[(**t).clone()]),
                // `&str`, by the prelude's impl.
                Ty::Ref(false, t) if **t == Ty::Str => return None,
                Ty::Extern(x) => {
                    x.desc.derives.contains(mirui_schema::api::Derives::DEFAULT)
                        || self.extern_method(x, "default").is_some()
                }
                Ty::Adt(_) | Ty::Generic(..) => return None,
                _ => false,
            }),
            _ => None,
        }
    }

    /// The arguments of a bare use of trait `tr` on `ty` (defaults only).
    fn default_args(&mut self, tr: DefId, ty: &Ty) -> Vec<Ty> {
        let n = self.params_of(tr).len();
        if n == 0 {
            return Vec::new();
        }
        // `Rhs = Self` style defaults; anything else stays open.
        (0..n).map(|_| ty.clone()).collect()
    }

    // ------------------------------------------------------------ associated types

    /// The type `<ty as tr>::name`.
    pub(crate) fn normalize(&mut self, ty: &Ty, tr: &TraitRef, name: &str) -> Ty {
        match self.solve(ty, tr) {
            Some(Source::Env(p)) => match p.assoc.iter().find(|(n, _)| n == name) {
                Some((_, t)) => t.clone(),
                None => self.projection(ty, tr, name),
            },
            Some(Source::Impl(def, args)) => {
                let item = self.impl_items(def).iter().copied().find(|&i| {
                    self.krate.def(i).kind == DefKind::AssocTy && self.krate.def(i).name == name
                });
                match item {
                    Some(i) => {
                        let idef = self.krate.def(i);
                        let ItemNode::AssocTy { ty: Some(t), .. } = &idef.node else {
                            return Ty::Error;
                        };
                        self.with_generics(def, &args, |cx| {
                            cx.lower_ty(idef.module, Some(ty), t, idef.file, None)
                        })
                    }
                    None => self.assoc_default(ty, tr, name),
                }
            }
            Some(Source::Builtin) => match ty {
                Ty::Error | Ty::Infer(_) => Ty::Error,
                _ => ty.clone(),
            },
            None => Ty::Error,
        }
    }

    fn assoc_default(&mut self, ty: &Ty, tr: &TraitRef, name: &str) -> Ty {
        let tdef = self.krate.def(tr.def);
        let item = self.impl_items(tr.def).iter().copied().find(|&i| {
            self.krate.def(i).kind == DefKind::AssocTy && self.krate.def(i).name == name
        });
        let Some(item) = item else { return Ty::Error };
        let ItemNode::AssocTy { ty: Some(t), .. } = &self.krate.def(item).node else {
            return Ty::Error;
        };
        let args = tr.args.clone();
        self.with_generics(tr.def, &args, |cx| {
            cx.lower_ty(tdef.module, Some(ty), t, tdef.file, None)
        })
    }

    /// A placeholder for a projection of a placeholder, with the bounds the
    /// trait declares on the associated type.
    fn projection(&mut self, ty: &Ty, tr: &TraitRef, name: &str) -> Ty {
        if let Some((.., t)) = self
            .mono
            .traits
            .projections
            .iter()
            .find(|(t, d, n, _)| t == ty && *d == tr.def && n == name)
        {
            return t.clone();
        }
        let shown = format!(
            "<{} as {}>::{name}",
            self.ty_name(ty),
            self.krate.def(tr.def).name
        );
        let p = self.new_opaque(shown);
        self.mono
            .traits
            .projections
            .push((ty.clone(), tr.def, name.to_string(), p.clone()));
        let tdef = self.krate.def(tr.def);
        let item = self.impl_items(tr.def).iter().copied().find(|&i| {
            self.krate.def(i).kind == DefKind::AssocTy && self.krate.def(i).name == name
        });
        if let Some(item) = item
            && let ItemNode::AssocTy { bounds, .. } = &self.krate.def(item).node
        {
            let mut out = Vec::new();
            let args = tr.args.clone();
            self.with_generics(tr.def, &args, |cx| {
                cx.push_bounds(tdef.module, tdef.file, &p, bounds, &mut out);
            });
            let out = self.elaborate(out);
            self.mono.traits.env.extend(out);
        }
        p
    }

    /// `Base::name` in a type: an associated type of a type parameter or
    /// of `Self`, found through the bounds of the item in scope, the impl
    /// being lowered, or the one trait with that associated type `base`
    /// implements.
    pub(crate) fn assoc_path_ty(
        &mut self,
        self_ty: Option<&Ty>,
        segs: &[String],
        span: Span,
    ) -> Option<Ty> {
        if segs.len() != 2 {
            return None;
        }
        let base = if segs[0] == "Self" {
            self_ty.cloned()?
        } else {
            self.generic_param(&segs[0])?
        };
        let name = &segs[1];
        let found = self.assoc_type(&base, name);
        Some(found.unwrap_or_else(|| {
            self.error(
                codes::ASSOC_TYPE,
                span,
                format!(
                    "associated type `{name}` not found for `{}`",
                    self.ty_name(&base)
                ),
            );
            Ty::Error
        }))
    }

    /// `<T as Trait>::Name` (or `<T>::Name`) in a type.
    pub(crate) fn qualified_ty(
        &mut self,
        module: DefId,
        self_ty: Option<&Ty>,
        q: &syn::QSelf,
        path: &syn::Path,
        file: FileId,
        span: Span,
    ) -> Ty {
        let base = self.lower_ty(module, self_ty, &q.ty, file, None);
        // Not known yet at a call: the signature is lowered again once the
        // arguments fix it (`settle_projections`).
        if base.is_error() || base.contains_infer() {
            return Ty::Error;
        }
        let Some(last) = path.segments.last() else {
            return Ty::Error;
        };
        let name = last.ident.to_string();
        let found = if q.position == 0 {
            self.assoc_type(&base, &name)
        } else {
            let mut tpath = path.clone();
            tpath.segments = path.segments.iter().take(q.position).cloned().collect();
            match self.lower_bound(module, file, &base, &tpath) {
                Bound::Trait(tr, _) if self.solve(&base, &tr).is_some() => {
                    Some(self.normalize(&base, &tr, &name))
                }
                Bound::Trait(tr, _) => {
                    let tr = self.trait_ref_name(&tr);
                    self.error(
                        codes::TRAIT_BOUND,
                        span,
                        format!(
                            "the trait bound `{}: {tr}` is not satisfied",
                            self.ty_name(&base)
                        ),
                    );
                    return Ty::Error;
                }
                _ => None,
            }
        };
        found.filter(|t| !t.is_error()).unwrap_or_else(|| {
            self.error(
                codes::ASSOC_TYPE,
                span,
                format!(
                    "associated type `{name}` not found for `{}`",
                    self.ty_name(&base)
                ),
            );
            Ty::Error
        })
    }

    fn assoc_type(&mut self, base: &Ty, name: &str) -> Option<Ty> {
        let has_assoc = |cx: &Self, tr: DefId| {
            cx.impl_items(tr)
                .iter()
                .any(|&i| cx.krate.def(i).kind == DefKind::AssocTy && cx.krate.def(i).name == name)
        };
        // Bounds of the placeholders being checked.
        let env: Vec<Pred> = self
            .mono
            .traits
            .env
            .iter()
            .filter(|p| p.ty == *base)
            .cloned()
            .collect();
        if let Some(p) = env.iter().find(|p| has_assoc(self, p.tr.def)) {
            return Some(self.normalize(base, &p.tr.clone(), name));
        }
        // Bounds of the item whose parameters are in scope.
        if let Some(&item) = self.mono.scope_items.last() {
            if let Some(preds) = self.predicates_of(item) {
                let args = self.scope_args(item, base);
                for p in preds {
                    let p = p.subst(&args);
                    if p.ty == *base && has_assoc(self, p.tr.def) {
                        return Some(self.normalize(base, &p.tr, name));
                    }
                }
            }
            // `Self::Name` inside a trait impl.
            let def = self.krate.def(item);
            let imp = if def.kind == DefKind::Impl {
                Some(item)
            } else {
                def.parent
            };
            if let Some(imp) = imp
                && self.krate.def(imp).kind == DefKind::Impl
                && let Some(tr) = self.impl_trait_ref(imp)
                && has_assoc(self, tr.def)
                && self.impl_self_ty(imp).is_some_and(|t| {
                    let n = self.params_of(imp).len();
                    match_ty(&t, base, &mut vec![None; n])
                })
            {
                let n = self.params_of(imp).len();
                let args = self.scope_args(imp, base);
                let tr = TraitRef {
                    def: tr.def,
                    args: tr
                        .args
                        .iter()
                        .map(|t| subst(t, &args[..n.min(args.len())]))
                        .collect(),
                };
                return Some(self.normalize(base, &tr, name));
            }
        }
        // The one trait with that associated type implemented by `base`.
        let traits: Vec<DefId> = self
            .krate
            .ids()
            .filter(|&t| self.krate.def(t).kind == DefKind::Trait && has_assoc(self, t))
            .collect();
        let mut hits = Vec::new();
        for t in traits {
            let args = self.default_args(t, base);
            let tr = TraitRef { def: t, args };
            if self.solve_by_impl(base, &tr).is_some() {
                hits.push(tr);
            }
        }
        match hits.as_slice() {
            [tr] => Some(self.normalize(base, &tr.clone(), name)),
            _ => None,
        }
    }

    /// The arguments bound to the parameters of `item` in the innermost
    /// scope, plus `Self` for a trait item.
    fn scope_args(&self, item: DefId, self_ty: &Ty) -> Vec<Ty> {
        let mut args: Vec<Ty> = self
            .params_of(item)
            .iter()
            .map(|p| self.generic_param(&p.name).unwrap_or(Ty::Error))
            .collect();
        args.push(self_ty.clone());
        args
    }

    // ------------------------------------------------------------ lookups for the checker

    /// A trait item named `name` of a placeholder, through its bounds; or,
    /// when several impls of one generic trait apply to `ty`, the trait's
    /// own item (the impl is chosen once the trait's arguments are known).
    /// `None` to continue with the ordinary lookup.
    pub(crate) fn trait_item_by_bounds(
        &self,
        ty: &Ty,
        only: Option<DefId>,
        name: &str,
    ) -> Option<Option<(DefId, DefId)>> {
        let item_of = |tr: DefId| {
            if only.is_some_and(|o| o != tr) {
                return None;
            }
            self.impl_items(tr)
                .iter()
                .copied()
                .find(|&i| self.krate.def(i).name == name)
                .map(|i| (i, tr))
        };
        if matches!(ty, Ty::Opaque(_)) || self.mono.traits.env.iter().any(|p| p.ty == *ty) {
            let found = self
                .mono
                .traits
                .env
                .iter()
                .filter(|p| p.ty == *ty)
                .find_map(|p| item_of(p.tr.def));
            if found.is_some() || matches!(ty, Ty::Opaque(_)) {
                return Some(found);
            }
        }
        let mut seen: Vec<DefId> = Vec::new();
        for i in &self.impls {
            let Some(tr) = i.trait_def else { continue };
            if only.is_some_and(|o| o != tr) {
                continue;
            }
            if !self.params_of(tr).is_empty()
                && super::mono::impl_matches(&i.self_ty, ty)
                && let Some(found) = item_of(tr)
            {
                if seen.contains(&tr) {
                    return Some(Some(found));
                }
                seen.push(tr);
            }
        }
        None
    }

    /// `ty` implements language trait `lang` by a bound of the definition
    /// being checked.
    pub(crate) fn bound_implements(&self, ty: &Ty, lang: &str) -> bool {
        self.mono
            .traits
            .env
            .iter()
            .any(|p| p.ty == *ty && self.krate.def(p.tr.def).attrs.lang.as_deref() == Some(lang))
    }

    /// The arguments of trait `tr` that `ty` implements it at: those of the
    /// bound or of the only impl; `None` when not known yet.
    pub(crate) fn trait_args_of(&mut self, ty: &Ty, tr: DefId) -> Option<Vec<Ty>> {
        if let Some(p) = self
            .mono
            .traits
            .env
            .iter()
            .find(|p| p.ty == *ty && p.tr.def == tr)
        {
            return Some(p.tr.args.clone());
        }
        let candidates: Vec<(DefId, Ty)> = self
            .impls
            .iter()
            .filter(|i| i.trait_def == Some(tr))
            .map(|i| (i.def, i.self_ty.clone()))
            .collect();
        let mut found = None;
        for (def, self_tmpl) in candidates {
            let n = self.params_of(def).len();
            let mut binds = vec![None; n];
            if !match_ty(&self_tmpl, ty, &mut binds) {
                continue;
            }
            let Some(iref) = self.impl_trait_ref(def) else {
                continue;
            };
            if found.is_some() {
                return None;
            }
            let args: Vec<Ty> = binds.into_iter().map(|b| b.unwrap_or(Ty::Error)).collect();
            found = Some(iref.args.iter().map(|t| subst(t, &args)).collect());
        }
        found
    }

    /// The method `name` of the operator trait `lang` for `ty` at `rhs`:
    /// (trait item or impl item, `Output`), when `ty` is a placeholder or a
    /// struct or enum.
    pub(crate) fn operator_impl(
        &mut self,
        lang: &str,
        method: &str,
        ty: &Ty,
        rhs: Option<&Ty>,
    ) -> Option<(DefId, Ty, Option<Ty>)> {
        let tr = self.lang_trait(lang)?;
        let mut args = self.default_args(tr, ty);
        if let (Some(r), Some(a)) = (rhs, args.first_mut()) {
            *a = r.clone();
        }
        // The bound's own `Rhs` when the placeholder has one bound of it.
        if let Some(p) = self
            .mono
            .traits
            .env
            .iter()
            .filter(|p| p.ty == *ty && p.tr.def == tr)
            .collect::<Vec<_>>()
            .first()
            && rhs.is_none_or(|r| matches!(r, Ty::Infer(_)))
        {
            args = p.tr.args.clone();
        }
        let trr = TraitRef { def: tr, args };
        let source = self.solve(ty, &trr)?;
        let item = match &source {
            Source::Impl(def, _) => self
                .impl_items(*def)
                .iter()
                .copied()
                .find(|&i| self.krate.def(i).name == method)?,
            _ => self
                .impl_items(tr)
                .iter()
                .copied()
                .find(|&i| self.krate.def(i).name == method)?,
        };
        let has_output = self
            .impl_items(tr)
            .iter()
            .any(|&i| self.krate.def(i).kind == DefKind::AssocTy);
        let out = if has_output {
            self.normalize(ty, &trr, "Output")
        } else {
            Ty::Unit
        };
        let rhs = match &source {
            Source::Impl(def, iargs) => self
                .impl_trait_ref(*def)
                .and_then(|r| r.args.first().map(|t| subst(t, iargs))),
            Source::Env(p) => p.tr.args.first().cloned(),
            Source::Builtin => trr.args.first().cloned(),
        };
        Some((item, out, rhs))
    }

    // ------------------------------------------------------------ checks

    /// Check that the generic arguments of a use of `item` satisfy its
    /// bounds; reported at `span`.
    pub(crate) fn check_bounds(
        &mut self,
        item: DefId,
        self_ty: Option<&Ty>,
        args: &[Ty],
        span: Span,
    ) -> bool {
        let Some(preds) = self.predicates_of(item) else {
            return true;
        };
        if preds.is_empty() {
            return true;
        }
        let mut all = args.to_vec();
        all.resize(self.params_of(item).len(), Ty::Error);
        all.push(self_ty.cloned().unwrap_or(Ty::Error));
        let mut ok = true;
        for p in preds {
            let p = p.subst(&all);
            if p.ty.contains_error() || p.ty.contains_infer() {
                continue;
            }
            if self.solve(&p.ty, &p.tr).is_none() {
                let tr = self.trait_ref_name(&p.tr);
                let d = Diagnostic::error(
                    codes::TRAIT_BOUND,
                    span,
                    format!(
                        "the trait bound `{}: {tr}` is not satisfied",
                        self.ty_name(&p.ty)
                    ),
                )
                .note(format!(
                    "required by a bound in `{}`",
                    self.krate.def(item).name
                ));
                self.diags.push(d);
                ok = false;
                continue;
            }
            for (name, want) in &p.assoc {
                let got = self.normalize(&p.ty, &p.tr, name);
                if !same(&got, want) {
                    let tr = self.trait_ref_name(&p.tr);
                    let d = Diagnostic::error(
                        codes::TRAIT_BOUND,
                        span,
                        format!(
                            "type mismatch resolving `<{} as {tr}>::{name} == {}`: it is `{}`",
                            self.ty_name(&p.ty),
                            self.ty_name(want),
                            self.ty_name(&got)
                        ),
                    )
                    .note(format!(
                        "required by a bound in `{}`",
                        self.krate.def(item).name
                    ));
                    self.diags.push(d);
                    ok = false;
                }
            }
        }
        ok
    }

    fn trait_ref_name(&self, tr: &TraitRef) -> String {
        let name = self.krate.def(tr.def).name.clone();
        if tr.args.is_empty() {
            return name;
        }
        let shown: Vec<String> = tr.args.iter().map(|t| self.ty_name(t)).collect();
        format!("{name}<{}>", shown.join(", "))
    }

    /// A call to a trait's own item for a concrete `Self`: the impl's item
    /// and arguments when the impl provides it.
    pub(crate) fn resolve_trait_call(
        &mut self,
        item: DefId,
        self_ty: Option<Ty>,
        args: Vec<Ty>,
    ) -> (DefId, Option<Ty>, Vec<Ty>) {
        let def = self.krate.def(item);
        let Some(tr) = def
            .parent
            .filter(|&p| self.krate.def(p).kind == DefKind::Trait)
        else {
            return (item, self_ty, args);
        };
        let Some(st) = self_ty.clone().filter(|t| !t.contains_opaque()) else {
            return (item, self_ty, args);
        };
        let k = self.params_of(tr).len().min(args.len());
        let trr = TraitRef {
            def: tr,
            args: args[..k].to_vec(),
        };
        if let Some(Source::Impl(imp, iargs)) = self.solve(&st, &trr)
            && let Some(&found) = self
                .impl_items(imp)
                .iter()
                .find(|&&i| self.krate.def(i).name == def.name)
        {
            let mut all = iargs;
            all.extend_from_slice(&args[k..]);
            return (found, None, all);
        }
        (item, self_ty, args)
    }

    /// `true` when the definition of `item` failed its check, so its
    /// instances report nothing more.
    pub(crate) fn definition_failed(&self, item: DefId) -> bool {
        self.mono.traits.failed.contains(&item)
    }

    /// Check the body of a generic function, method of a generic impl, or
    /// default method of a trait against its bounds.
    pub(crate) fn check_definition(&mut self, item: DefId) {
        let def = self.krate.def(item);
        if self.is_prelude(item) || def.attrs.intrinsic {
            return;
        }
        let ItemNode::Fn { body: Some(_), .. } = &def.node else {
            return;
        };
        let in_trait = def
            .parent
            .is_some_and(|p| self.krate.def(p).kind == DefKind::Trait);
        let params = self.params_of(item);
        if params.is_empty() && !in_trait {
            return;
        }
        let Some(preds) = self.predicates_of(item) else {
            return;
        };
        let mut args: Vec<Ty> = Vec::new();
        for p in &params {
            let t = match p.konst {
                Some(_) => Ty::ConstArg(SAMPLE_LEN),
                None => self.new_opaque(p.name.clone()),
            };
            args.push(t);
        }
        let self_ty = in_trait.then(|| self.new_opaque("Self".into()));
        let mut all = args.clone();
        all.push(self_ty.clone().unwrap_or(Ty::Error));
        let assumed: Vec<Pred> = preds.iter().map(|p| p.subst(&all)).collect();
        let saved_env = std::mem::take(&mut self.mono.traits.env);
        let env = self.elaborate(assumed);
        self.mono.traits.env = env;
        let mark = self.mark();
        let before = self.diags.error_count();
        self.with_generics(item, &args, |cx| {
            let mut sig = cx.fn_sig_inner(item, self_ty.as_ref());
            let mut row_params: Vec<Option<super::RowParam>> = Vec::new();
            for p in &sig.params {
                let rp = match p {
                    Ty::Ref(mutable, inner) => match inner.as_ref() {
                        Ty::Extern(x)
                            if matches!(
                                x.desc.kind,
                                mirui_schema::api::TypeKind::Opaque { .. }
                            ) =>
                        {
                            cx.catalog
                                .find_component(x.namespace, x.desc.name)
                                .map(|entry| super::RowParam {
                                    comp: crate::thir::CompRef::Native(crate::thir::NativeComp {
                                        namespace: entry.namespace,
                                        id: entry.id.unwrap_or(0),
                                        desc: entry.item,
                                    }),
                                    mutable: *mutable,
                                })
                        }
                        _ => None,
                    },
                    _ => None,
                };
                row_params.push(rp);
            }
            if row_params.iter().any(Option::is_some)
                && let Some(entity_desc) = cx.catalog.find_type("mirui", "Entity")
            {
                let entity_ty = cx.extern_ty("mirui", entity_desc);
                for (slot, rp) in sig.params.iter_mut().zip(row_params.iter()) {
                    if rp.is_some() {
                        *slot = entity_ty.clone();
                    }
                }
            } else {
                row_params.clear();
            }
            let resolved_self = cx.self_ty_of(item, self_ty.as_ref());
            let _ = super::expr::lower_fn_body(cx, item, resolved_self, &sig, &row_params);
        });
        if self.diags.error_count() > before {
            self.mono.traits.failed.insert(item);
        }
        self.rollback(mark);
        self.mono.traits.env = saved_env;
    }

    // ------------------------------------------------------------ impls

    /// Check a trait impl against its trait: item kinds, method generics,
    /// signatures and bounds, const types, the bounds of associated types,
    /// and the supertraits of `Self`. The impl's parameters are placeholders.
    pub(crate) fn check_impl_against_trait(&mut self, impl_def: DefId) {
        if self.is_prelude(impl_def) {
            return;
        }
        let Some(tref) = self.impl_trait_ref(impl_def) else {
            return;
        };
        let Some(self_tmpl) = self.impl_self_ty(impl_def) else {
            return;
        };
        let impl_preds = self.predicates_of(impl_def);
        let iargs: Vec<Ty> = self
            .params_of_impl(impl_def)
            .into_iter()
            .map(|p| self.placeholder(&p))
            .collect();
        let self_ty = subst(&self_tmpl, &iargs);
        if self_ty.contains_error() {
            return;
        }
        let tr = TraitRef {
            def: tref.def,
            args: tref.args.iter().map(|t| subst(t, &iargs)).collect(),
        };
        let impl_env: Vec<Pred> = impl_preds
            .iter()
            .flatten()
            .map(|p| p.subst(&iargs))
            .collect();
        let saved_env = std::mem::take(&mut self.mono.traits.env);
        self.mono.traits.env = self.elaborate(impl_env.clone());
        let mark = self.mark();
        let cx = ImplCx {
            impl_def,
            iargs,
            self_ty,
            tr,
            impl_env,
            known: impl_preds.is_some(),
        };
        self.check_supertraits(&cx);
        let krate = self.krate;
        let titems = self.impl_items(cx.tr.def);
        for &item in self.impl_items(impl_def) {
            let def = krate.def(item);
            let Some(&ti) = titems.iter().find(|&&t| krate.def(t).name == def.name) else {
                continue;
            };
            let tdef = krate.def(ti);
            if tdef.kind != def.kind {
                let d = Diagnostic::error(
                    codes::IMPL_MISMATCH,
                    def.span,
                    format!(
                        "item `{}` is {}, which doesn't match its trait `{}`",
                        def.name,
                        kind_name(def.kind),
                        self.trait_ref_name(&cx.tr)
                    ),
                )
                .note(format!(
                    "the trait declares `{}` as {}",
                    def.name,
                    kind_name(tdef.kind)
                ));
                self.diags.push(d);
                continue;
            }
            match def.kind {
                DefKind::Fn => self.compare_method(&cx, item, ti),
                DefKind::Const => self.compare_const(&cx, item, ti),
                DefKind::AssocTy => self.check_assoc_ty(&cx, item, ti),
                _ => {}
            }
        }
        self.rollback(mark);
        self.mono.traits.env = saved_env;
    }

    fn placeholder(&mut self, p: &super::mono::GenericParam) -> Ty {
        match p.konst {
            Some(_) => Ty::ConstArg(SAMPLE_LEN),
            None => self.new_opaque(p.name.clone()),
        }
    }

    /// Every supertrait of the implemented trait holds for `Self`.
    fn check_supertraits(&mut self, cx: &ImplCx) {
        let me = Pred {
            ty: cx.self_ty.clone(),
            tr: cx.tr.clone(),
            assoc: Vec::new(),
        };
        for sp in self.supertraits(&me) {
            if self.solve(&sp.ty, &sp.tr).is_some() {
                continue;
            }
            let d = Diagnostic::error(
                codes::TRAIT_BOUND,
                self.krate.def(cx.impl_def).span,
                format!(
                    "the trait bound `{}: {}` is not satisfied",
                    self.ty_name(&sp.ty),
                    self.trait_ref_name(&sp.tr)
                ),
            )
            .note(format!(
                "`{}` is a supertrait of `{}`, so it must be implemented too",
                self.trait_ref_name(&sp.tr),
                self.trait_ref_name(&cx.tr)
            ));
            self.diags.push(d);
        }
    }

    fn mismatch(&mut self, span: Span, msg: String, note: Option<String>) {
        let mut d = Diagnostic::error(codes::IMPL_MISMATCH, span, msg);
        if let Some(n) = note {
            d = d.note(n);
        }
        self.diags.push(d);
    }

    /// A method of the impl against its declaration in the trait.
    fn compare_method(&mut self, cx: &ImplCx, item: DefId, ti: DefId) {
        let krate = self.krate;
        let (def, tdef) = (krate.def(item), krate.def(ti));
        let ItemNode::Fn { sig, .. } = &def.node else {
            return;
        };
        let name = &def.name;
        let ip = self.params_of(item);
        let tp = self.params_of(ti);
        let own_i = ip.get(cx.iargs.len()..).unwrap_or_default();
        let own_t = tp.get(cx.tr.args.len()..).unwrap_or_default();
        let sig_span = Span::of_node(def.file, sig);
        if own_i.len() != own_t.len() {
            let msg = format!(
                "method `{name}` has {} generic parameter{} but its trait declaration has {}",
                own_i.len(),
                if own_i.len() == 1 { "" } else { "s" },
                own_t.len()
            );
            self.mismatch(sig_span, msg, None);
            return;
        }
        if own_i
            .iter()
            .zip(own_t)
            .any(|(a, b)| a.konst.is_some() != b.konst.is_some())
        {
            let msg = format!("method `{name}` has an incompatible generic parameter for trait");
            self.mismatch(sig_span, msg, None);
            return;
        }
        let own: Vec<Ty> = own_i.iter().map(|p| self.placeholder(p)).collect();
        let mut iall = cx.iargs.clone();
        iall.extend(own.iter().cloned());
        let mut tall = cx.tr.args.clone();
        tall.extend(own.iter().cloned());
        // Errors in either signature are reported where it is lowered.
        let saved = std::mem::take(&mut self.diags);
        let isig = self.with_generics(item, &iall, |c| c.fn_sig_inner(item, None));
        let self_ty = cx.self_ty.clone();
        let tsig = self.with_generics(ti, &tall, |c| c.fn_sig_inner(ti, Some(&self_ty)));
        self.diags = saved;
        let tname = format!("{}::{}", krate.def(cx.tr.def).name, tdef.name);
        match (tsig.receiver.is_some(), isig.receiver.is_some()) {
            (true, false) => {
                let msg = format!(
                    "method `{name}` has a `self` declaration in the trait, but not in the impl"
                );
                return self.mismatch(sig_span, msg, None);
            }
            (false, true) => {
                let msg = format!(
                    "method `{name}` has a `self` declaration in the impl, but not in the trait"
                );
                return self.mismatch(sig_span, msg, None);
            }
            _ => {}
        }
        if isig.params.len() != tsig.params.len() {
            let msg = format!(
                "method `{name}` has {} parameter{} but the declaration in trait `{tname}` has {}",
                isig.params.len(),
                if isig.params.len() == 1 { "" } else { "s" },
                tsig.params.len()
            );
            return self.mismatch(sig_span, msg, None);
        }
        let inputs: Vec<Span> = sig
            .inputs
            .iter()
            .map(|i| Span::of_node(def.file, i))
            .collect();
        let ret_span = match &sig.output {
            syn::ReturnType::Type(_, t) => Span::of_node(def.file, t),
            syn::ReturnType::Default => sig_span,
        };
        let pairs = isig
            .params
            .iter()
            .zip(&tsig.params)
            .zip(inputs)
            .chain(std::iter::once(((&isig.ret, &tsig.ret), ret_span)));
        for ((i, t), span) in pairs {
            if !same(i, t) {
                let msg = format!(
                    "method `{name}` has an incompatible type for trait: expected `{}`, found `{}`",
                    self.ty_name(t),
                    self.ty_name(i)
                );
                let note = format!("type in trait `{tname}`: `{}`", self.ty_name(t));
                return self.mismatch(span, msg, Some(note));
            }
        }
        // Bounds: the impl method may assume only what the trait method does.
        let (Some(ipreds), Some(tpreds)) = (self.predicates_of(item), self.predicates_of(ti))
        else {
            return;
        };
        if !cx.known {
            return;
        }
        let mut tall_self = tall;
        tall_self.resize(tp.len(), Ty::Error);
        tall_self.push(cx.self_ty.clone());
        let mut assumed = cx.impl_env.clone();
        assumed.extend(tpreds.iter().map(|p| p.subst(&tall_self)));
        let env = self.elaborate(assumed);
        let outer = std::mem::replace(&mut self.mono.traits.env, env);
        for p in ipreds {
            let p = p.subst(&iall);
            if p.ty.contains_error() || self.solve(&p.ty, &p.tr).is_some() {
                continue;
            }
            let msg = format!(
                "impl has stricter requirements than trait: `{}: {}`",
                self.ty_name(&p.ty),
                self.trait_ref_name(&p.tr)
            );
            let note = format!("the declaration in trait `{tname}` has no such bound");
            self.mismatch(sig_span, msg, Some(note));
            break;
        }
        self.mono.traits.env = outer;
    }

    /// A const of the impl has the type the trait declares.
    fn compare_const(&mut self, cx: &ImplCx, item: DefId, ti: DefId) {
        let krate = self.krate;
        let (def, tdef) = (krate.def(item), krate.def(ti));
        let (ItemNode::Const { ty: it, .. }, ItemNode::Const { ty: tt, .. }) =
            (&def.node, &tdef.node)
        else {
            return;
        };
        let st = cx.self_ty.clone();
        let saved = std::mem::take(&mut self.diags);
        let got = self.with_generics(item, &cx.iargs, |c| {
            c.lower_ty(def.module, Some(&st), it, def.file, None)
        });
        let want = self.with_generics(ti, &cx.tr.args, |c| {
            c.lower_ty(tdef.module, Some(&st), tt, tdef.file, None)
        });
        self.diags = saved;
        if !same(&got, &want) {
            let msg = format!(
                "implemented const `{}` has an incompatible type for trait: expected `{}`, found `{}`",
                def.name,
                self.ty_name(&want),
                self.ty_name(&got)
            );
            self.mismatch(Span::of_node(def.file, it.as_ref()), msg, None);
        }
    }

    /// The type an impl gives an associated type satisfies the trait's
    /// bounds on it.
    fn check_assoc_ty(&mut self, cx: &ImplCx, item: DefId, ti: DefId) {
        let krate = self.krate;
        let (def, tdef) = (krate.def(item), krate.def(ti));
        let (ItemNode::AssocTy { ty: Some(t), .. }, ItemNode::AssocTy { bounds, .. }) =
            (&def.node, &tdef.node)
        else {
            return;
        };
        if bounds.is_empty() {
            return;
        }
        let st = cx.self_ty.clone();
        let saved = std::mem::take(&mut self.diags);
        let at = self.with_generics(item, &cx.iargs, |c| {
            c.lower_ty(def.module, Some(&st), t, def.file, None)
        });
        let mut preds = Vec::new();
        let trd = self.krate.def(cx.tr.def);
        self.with_generics(cx.tr.def, &cx.tr.args, |c| {
            for b in bounds {
                let syn::TypeParamBound::Trait(tb) = b else {
                    continue;
                };
                if !matches!(tb.modifier, syn::TraitBoundModifier::None) {
                    continue;
                }
                if let Bound::Trait(tr, assoc) = c.lower_bound(trd.module, trd.file, &st, &tb.path)
                {
                    preds.push(Pred {
                        ty: at.clone(),
                        tr,
                        assoc,
                    });
                }
            }
        });
        self.diags = saved;
        if at.contains_error() {
            return;
        }
        for p in preds {
            if self.solve(&p.ty, &p.tr).is_some() {
                continue;
            }
            let d = Diagnostic::error(
                codes::TRAIT_BOUND,
                Span::of_node(def.file, t.as_ref()),
                format!(
                    "the trait bound `{}: {}` is not satisfied",
                    self.ty_name(&p.ty),
                    self.trait_ref_name(&p.tr)
                ),
            )
            .note(format!(
                "required by a bound in `{}::{}`",
                trd.name, tdef.name
            ));
            self.diags.push(d);
        }
    }

    fn mark(&self) -> Mark {
        Mark {
            fns: self.fns.len(),
            consts: self.consts.keys().copied().collect(),
            const_defs: self.const_defs.len(),
        }
    }

    /// Forget the instances and constants created since `mark`.
    fn rollback(&mut self, mark: Mark) {
        let n = mark.fns;
        self.fns.truncate(n);
        self.instance_keys.truncate(n);
        self.instances.retain(|_, id| (id.0 as usize) < n);
        self.queue.retain(|id| (id.0 as usize) < n);
        let keep: HashSet<DefId> = mark.consts.into_iter().collect();
        self.consts.retain(|k, _| keep.contains(k));
        self.const_defs.truncate(mark.const_defs);
    }

    /// Lower an instance of `item`, dropping what it reports when the
    /// definition already failed its check.
    pub(crate) fn quietly_if_failed(&mut self, item: DefId, f: impl FnOnce(&mut Self)) {
        if !self.definition_failed(item) {
            f(self);
            return;
        }
        let saved = std::mem::take(&mut self.diags);
        f(self);
        self.diags = saved;
    }
}

impl FnCx<'_, '_> {
    /// Operators on a placeholder or a struct or enum go through the
    /// operator traits (`std::ops::Add`, ...).
    pub(crate) fn overloadable(&self, ty: &Ty) -> bool {
        matches!(
            self.shallow(ty),
            Ty::Opaque(_) | Ty::Adt(_) | Ty::Generic(..)
        )
    }

    /// `l op r` (`l op= r` when `assign`) through the operator trait; the
    /// operands back when the left one is not [`Self::overloadable`].
    pub(crate) fn overloaded_binary(
        &mut self,
        op: BinOp,
        assign: bool,
        l: Expr,
        r: Expr,
        span: Span,
    ) -> Result<Expr, Box<(Expr, Expr)>> {
        let lt = self.shallow(&l.ty);
        let Some((lang, method)) = binop_trait(op, assign).filter(|_| self.overloadable(&lt))
        else {
            return Err(Box::new((l, r)));
        };
        let rt = self.shallow(&r.ty);
        let Some((item, out, rhs)) = self.cx.operator_impl(lang, method, &lt, Some(&rt)) else {
            let symbol = format!("{}{}", op.symbol(), if assign { "=" } else { "" });
            self.missing_operator(&lt, &symbol, lang, span);
            return Ok(err_expr(span));
        };
        let r = match rhs {
            Some(t) => self.coerce(r, &t),
            None => r,
        };
        let l = if assign { self.autoref(l, true) } else { l };
        let id = self.method_instance(item, lt);
        let ty = if assign { Ty::Unit } else { out };
        Ok(mk(
            ExprKind::Call {
                callee: Callee::Fn(id),
                args: vec![l, r],
            },
            ty,
            span,
        ))
    }

    /// `-e` / `!e` through `Neg` / `Not`; the operand back when it is not
    /// [`Self::overloadable`].
    pub(crate) fn overloaded_unary(
        &mut self,
        lang: &str,
        method: &str,
        e: Expr,
        span: Span,
    ) -> Result<Expr, Box<Expr>> {
        let t = self.shallow(&e.ty);
        if !self.overloadable(&t) {
            return Err(Box::new(e));
        }
        let Some((item, out, _)) = self.cx.operator_impl(lang, method, &t, None) else {
            let symbol = if lang == "Neg" { "-" } else { "!" };
            self.missing_operator(&t, symbol, lang, span);
            return Ok(err_expr(span));
        };
        let id = self.method_instance(item, t);
        Ok(mk(
            ExprKind::Call {
                callee: Callee::Fn(id),
                args: vec![e],
            },
            out,
            span,
        ))
    }

    fn missing_operator(&mut self, ty: &Ty, symbol: &str, lang: &str, span: Span) {
        let shown = self.show(ty);
        let help = match ty {
            Ty::Opaque(_) => format!("add the bound `{shown}: std::ops::{lang}`"),
            _ => format!("implement `std::ops::{lang}` for `{shown}`"),
        };
        self.push_diag(
            Diagnostic::error(
                codes::BAD_OPERANDS,
                span,
                format!("cannot apply `{symbol}` to `{shown}`"),
            )
            .help(help),
        );
    }

    /// An associated constant of a placeholder: a value of its declared
    /// type (the body is only checked, never run).
    pub(crate) fn bound_const(&mut self, owner: &Ty, item: DefId, span: Span) -> Option<Expr> {
        if !owner.contains_opaque() {
            return None;
        }
        let def = self.cx.def(item);
        let ItemNode::Const { ty, .. } = &def.node else {
            return None;
        };
        let tr = def.parent?;
        let args = self.cx.trait_args_of(owner, tr).unwrap_or_default();
        let owner = owner.clone();
        let t = self.cx.with_generics(tr, &args, |cx| {
            cx.lower_ty(def.module, Some(&owner), ty, def.file, None)
        });
        Some(mk(ExprKind::Const(item), t, span))
    }

    /// The signature of a generic call again once the arguments fixed its
    /// type parameters, when it projects from them (`Vec<S::Unit>`).
    pub(crate) fn settle_projections(
        &mut self,
        item: DefId,
        self_ty: Option<&Ty>,
        gargs: &[Ty],
        sig: FnSig,
    ) -> FnSig {
        if gargs.is_empty()
            || !(sig.ret.contains_error() || sig.params.iter().any(Ty::contains_error))
        {
            return sig;
        }
        let mut unresolved = false;
        let args: Vec<Ty> = gargs
            .iter()
            .map(|t| self.vars.resolve(t, &mut unresolved))
            .collect();
        let st = self_ty.map(|t| self.vars.resolve(t, &mut unresolved));
        if unresolved || args.iter().any(Ty::contains_error) {
            return sig;
        }
        self.cx.fn_sig_with(item, st.as_ref(), &args)
    }

    /// The help for a comparison whose operand type lacks `tr`.
    pub(crate) fn comparison_help(&self, ty: &Ty, tr: &str) -> String {
        match self.shallow(ty) {
            Ty::Opaque(_) => format!("add the bound `{}: {tr}`", self.show(ty)),
            _ => format!("add `#[derive({tr})]` to the type"),
        }
    }
}

impl FnCx<'_, '_> {
    /// The target of a qualified path in an expression: `<T as Tr>::item`
    /// (the item of `Tr` for `T`, which must implement it) or `<T>::item`
    /// (as `T::item`).
    pub(crate) fn qualified_target(
        &mut self,
        p: &syn::ExprPath,
        span: Span,
    ) -> Option<ValueTarget> {
        let q = p.qself.as_ref()?;
        let base = self.lower_ty(&q.ty);
        let base = self.shallow(&base);
        let segs = path_segments(&p.path);
        let name = segs.last()?.clone();
        if q.position == 0 {
            if segs.len() != 1 {
                self.error(
                    codes::UNRESOLVED_NAME,
                    span,
                    format!(
                        "cannot find `{}` in `<{}>`",
                        segs.join("::"),
                        self.show(&base)
                    ),
                );
                return None;
            }
            return self.assoc_target(base, &name, &p.path, span);
        }
        let trait_segs = &segs[..q.position];
        let tr = match self
            .cx
            .res
            .resolve_segments(self.module, trait_segs, Ns::Type)
        {
            Some(pr) if pr.consumed == trait_segs.len() => match pr.res {
                Res::Def(t) if self.cx.def(t).kind == DefKind::Trait => t,
                _ => {
                    self.error(
                        codes::UNRESOLVED_NAME,
                        span,
                        format!("expected a trait, found `{}`", trait_segs.join("::")),
                    );
                    return None;
                }
            },
            _ => {
                let path = trait_segs.join("::");
                let cx = &mut *self.cx;
                cx.res
                    .report_unresolved(&mut cx.diags, span, &path, Ns::Type);
                return None;
            }
        };
        if q.position + 1 != segs.len() {
            self.error(
                codes::UNRESOLVED_NAME,
                span,
                format!(
                    "cannot find `{}` in trait `{}`",
                    segs[q.position..].join("::"),
                    self.cx.def(tr).name
                ),
            );
            return None;
        }
        if !self
            .cx
            .impl_items(tr)
            .iter()
            .any(|&i| self.cx.def(i).name == name)
        {
            self.error(
                codes::NO_METHOD,
                span,
                format!(
                    "cannot find method or associated constant `{name}` in trait `{}`",
                    self.cx.def(tr).name
                ),
            );
            return None;
        }
        if matches!(base, Ty::Infer(_)) {
            return Some(ValueTarget::TraitItem(tr, name));
        }
        if base.contains_error() {
            return None;
        }
        // `base: Tr<args>` must hold.
        let mut trait_path = p.path.clone();
        while trait_path.segments.len() > q.position {
            trait_path.segments.pop();
        }
        let (module, file) = (self.module, self.file);
        if let Bound::Trait(tref, _) = self.cx.lower_bound(module, file, &base, &trait_path)
            && !tref.args.iter().any(|t| t.contains_infer())
            && self.cx.solve(&base, &tref).is_none()
        {
            let shown = self.cx.trait_ref_name(&tref);
            self.error(
                codes::TRAIT_BOUND,
                span,
                format!(
                    "the trait bound `{}: {shown}` is not satisfied",
                    self.show(&base)
                ),
            );
            return None;
        }
        match self.cx.trait_item_in(&base, Some(tr), &name) {
            Some((item, _)) => Some(ValueTarget::Assoc(base, item)),
            None => Some(ValueTarget::TraitItem(tr, name)),
        }
    }
}

impl FnCx<'_, '_> {
    /// `x.into()` as `<E as From<T>>::from(x)`, `E` the expected type and
    /// `T` the type of `x`, when `E: From<T>` holds.
    pub(crate) fn convert_via_from(
        &mut self,
        recv: &Expr,
        t: &Ty,
        expected: Option<&Ty>,
        span: Span,
    ) -> Option<Expr> {
        let to = self.shallow(expected?);
        if to.contains_infer() || to.contains_error() || t.contains_infer() || *t == to {
            return None;
        }
        let tr = self.cx.lang_trait("From")?;
        let trr = TraitRef {
            def: tr,
            args: vec![t.clone()],
        };
        let Some(source) = self.cx.solve(&to, &trr) else {
            if let Ty::Extern(x) = &to
                && !self.described_from(x, span).is_empty()
            {
                return Some(self.described_into(recv.clone(), x, span));
            }
            // Nothing else converts into a module type, `String` or `char`.
            let own = matches!(to, Ty::Adt(_) | Ty::Generic(..) | Ty::String | Ty::Char)
                && !matches!(t, Ty::Extern(_) | Ty::Model(_))
                && self.cx.inherent_item(t, "into").is_none()
                && self.cx.trait_item(t, "into").is_none();
            if !own {
                return None;
            }
            let d = Diagnostic::error(
                codes::TRAIT_BOUND,
                span,
                format!(
                    "the trait bound `{}: From<{}>` is not satisfied",
                    self.show(&to),
                    self.show(t)
                ),
            )
            .note("required for `into()`, which converts through `From` of the target type");
            self.push_diag(d);
            return Some(err_expr(span));
        };
        let item = match source {
            Source::Impl(def, _) => self
                .cx
                .impl_items(def)
                .iter()
                .copied()
                .find(|&i| self.cx.def(i).name == "from")?,
            Source::Env(_) => self
                .cx
                .impl_items(tr)
                .iter()
                .copied()
                .find(|&i| self.cx.def(i).name == "from")?,
            Source::Builtin => return None,
        };
        let id = self.method_instance(item, to.clone());
        Some(mk(
            ExprKind::Call {
                callee: Callee::Fn(id),
                args: vec![recv.clone()],
            },
            to,
            span,
        ))
    }
}

impl FnCx<'_, '_> {
    /// The type of a numeric literal `n` in `n.into()`: the source type of
    /// the one `From` impl of the expected type taking that kind of number,
    /// else `i32` / `f64` as rustc falls back.
    pub(crate) fn literal_type_for_into(&mut self, t: &Ty, expected: Option<&Ty>) -> Option<Ty> {
        let int = self.vars.is_int_var(t);
        if !int && !self.vars.is_float_var(t) {
            return None;
        }
        let fallback = if int {
            Ty::Int(crate::resolve_names::IntTy::I32)
        } else {
            Ty::Float(crate::resolve_names::FloatTy::F64)
        };
        let Some(to) = expected.map(|e| self.shallow(e)) else {
            return Some(fallback);
        };
        if let Ty::Extern(x) = &to {
            let span = Span::default();
            return Some(
                self.described_from_literal(x, int, span)
                    .unwrap_or(fallback),
            );
        }
        let Some(tr) = self.cx.lang_trait("From") else {
            return Some(fallback);
        };
        let impls: Vec<DefId> = self
            .cx
            .impls
            .iter()
            .filter(|i| i.trait_def == Some(tr) && super::mono::impl_matches(&i.self_ty, &to))
            .map(|i| i.def)
            .collect();
        let mut sources: Vec<Ty> = Vec::new();
        for imp in impls {
            if let Some(src) = self
                .cx
                .impl_trait_ref(imp)
                .and_then(|r| r.args.first().cloned())
                && (int && matches!(src, Ty::Int(_)) || !int && matches!(src, Ty::Float(_)))
                && !sources.contains(&src)
            {
                sources.push(src);
            }
        }
        match sources.as_slice() {
            [one] => Some(one.clone()),
            _ => Some(fallback),
        }
    }
}
