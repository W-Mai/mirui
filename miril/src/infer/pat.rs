//! Pattern checking with default binding modes ("match ergonomics").

use super::expr::{FnCx, ValueTarget};
use crate::diag::{Span, codes};
use crate::hir::{DefKind, ItemNode};
use crate::resolve_names::{Lang, Res};
use crate::thir::*;
use syn::ext::IdentExt;

impl FnCx<'_, '_> {
    pub fn pat(&mut self, p: &syn::Pat, expected: &Ty) -> Pat {
        self.pat_mode(p, expected, None)
    }

    /// `mode`: `Some(mutable)` when matching through a reference implicitly,
    /// so bindings bind by reference.
    fn pat_mode(&mut self, p: &syn::Pat, expected: &Ty, mode: Option<bool>) -> Pat {
        let span = self.span(p);
        // Non-reference patterns against a reference: deref implicitly.
        if !matches!(
            p,
            syn::Pat::Ident(_)
                | syn::Pat::Wild(_)
                | syn::Pat::Reference(_)
                | syn::Pat::Paren(_)
                | syn::Pat::Type(_)
                | syn::Pat::Or(_)
        ) && !is_lit_str_pat(p)
            && let Ty::Ref(m, inner) = self.shallow(expected)
        {
            let new_mode = Some(match mode {
                Some(outer) => outer && m,
                None => m,
            });
            let sub = self.pat_mode(p, &inner, new_mode);
            return Pat {
                kind: PatKind::Deref(Box::new(sub)),
                ty: expected.clone(),
                span,
            };
        }
        let kind = match p {
            syn::Pat::Wild(_) => PatKind::Wild,
            syn::Pat::Paren(pp) => return self.pat_mode(&pp.pat, expected, mode),
            syn::Pat::Type(pt) => {
                let t = self.lower_ty(&pt.ty);
                if !self.vars.unify(&t, expected) {
                    self.mismatch(span, expected, &t);
                }
                return self.pat_mode(&pt.pat, expected, mode);
            }
            syn::Pat::Ident(pi) => {
                let name = pi.ident.unraw().to_string();
                // A bare identifier may name a unit struct, unit variant or constant.
                if pi.by_ref.is_none() && pi.mutability.is_none() && pi.subpat.is_none() {
                    if let Some(k) = self.ident_as_path_pat(&name, expected, span) {
                        return k;
                    }
                }
                let sub = pi
                    .subpat
                    .as_ref()
                    .map(|(_, s)| Box::new(self.pat_mode(s, expected, mode)));
                let by_ref = match (&pi.by_ref, mode) {
                    (Some(_), _) => Some(pi.mutability.is_some()),
                    (None, Some(m)) => Some(m),
                    (None, None) => None,
                };
                let local_ty = match by_ref {
                    Some(m) => Ty::Ref(m, Box::new(expected.clone())),
                    None => expected.clone(),
                };
                let mutable = pi.mutability.is_some() && pi.by_ref.is_none();
                let shared = self
                    .or_binds
                    .last()
                    .and_then(|b| b.iter().find(|(n, _)| *n == name).map(|(_, id)| *id));
                let id = match shared {
                    Some(id) => {
                        let first = self.locals[id.0 as usize].ty.clone();
                        if !self.vars.unify(&first, &local_ty) {
                            self.mismatch(span, &first, &local_ty);
                        }
                        id
                    }
                    None => self.new_local(&name, local_ty, mutable, span),
                };
                self.bind_name(&name, id);
                PatKind::Binding {
                    local: id,
                    by_ref,
                    sub,
                }
            }
            syn::Pat::Lit(l) => {
                let e = self.expr(&syn::Expr::Lit(l.clone()), Some(expected));
                match e.kind {
                    ExprKind::Lit(Lit::Str(s)) => {
                        // String literal patterns match `&str`.
                        if !self
                            .vars
                            .unify(expected, &Ty::Ref(false, Box::new(Ty::Str)))
                        {
                            self.mismatch(span, expected, &e.ty);
                        }
                        PatKind::Lit(Lit::Str(s))
                    }
                    ExprKind::Lit(lit) => {
                        if !self.vars.unify(&e.ty, expected) {
                            self.mismatch(span, expected, &e.ty);
                        }
                        PatKind::Lit(lit)
                    }
                    _ => PatKind::Wild,
                }
            }
            syn::Pat::Range(r) => {
                let lo = r.start.as_ref().and_then(|e| self.pat_lit(e, expected));
                let hi = r.end.as_ref().and_then(|e| self.pat_lit(e, expected));
                PatKind::Range {
                    lo,
                    hi,
                    inclusive: matches!(r.limits, syn::RangeLimits::Closed(_)),
                }
            }
            syn::Pat::Reference(r) => {
                let inner = match self.shallow(expected) {
                    Ty::Ref(_, inner) => *inner,
                    Ty::Error => Ty::Error,
                    other => {
                        let shown = self.show(&other);
                        self.error(
                            codes::TYPE_MISMATCH,
                            span,
                            format!(
                                "mismatched types: expected `{shown}`, found a reference pattern"
                            ),
                        );
                        Ty::Error
                    }
                };
                let sub = self.pat_mode(&r.pat, &inner, None);
                PatKind::Deref(Box::new(sub))
            }
            syn::Pat::Tuple(t) => {
                let has_rest = t.elems.iter().any(|e| matches!(e, syn::Pat::Rest(_)));
                let tys = match self.shallow(expected) {
                    Ty::Tuple(ts) => ts,
                    Ty::Unit if t.elems.is_empty() => Vec::new(),
                    Ty::Infer(_) if !has_rest => {
                        let ts: Vec<Ty> = t.elems.iter().map(|_| self.vars.general()).collect();
                        self.vars.unify(expected, &Ty::Tuple(ts.clone()));
                        ts
                    }
                    Ty::Error => vec![Ty::Error; t.elems.len()],
                    other => {
                        let shown = self.show(&other);
                        self.error(
                            codes::TYPE_MISMATCH,
                            span,
                            format!("mismatched types: expected `{shown}`, found a tuple pattern"),
                        );
                        vec![Ty::Error; t.elems.len()]
                    }
                };
                let pats = self.positional(&t.elems, &tys, mode, span);
                PatKind::Tuple(pats.into_iter().map(|(_, p)| p).collect())
            }
            syn::Pat::TupleStruct(ts) => {
                return self.ctor_pat(&ts.path, Some(&ts.elems), None, expected, mode, span);
            }
            syn::Pat::Struct(s) => {
                return self.ctor_pat(&s.path, None, Some(s), expected, mode, span);
            }
            syn::Pat::Path(pp) => {
                return self.ctor_pat(&pp.path, None, None, expected, mode, span);
            }
            syn::Pat::Or(o) => {
                let mut alts = Vec::new();
                let first_local = self.locals.len();
                let mut first_ids = std::collections::BTreeSet::new();
                for (i, c) in o.cases.iter().enumerate() {
                    let alt = self.pat_mode(c, expected, mode);
                    if i == 0 {
                        first_ids = alt.bindings().into_iter().collect();
                        let names = (first_local..self.locals.len())
                            .map(|l| (self.locals[l].name.clone(), LocalId(l as u32)))
                            .collect();
                        self.or_binds.push(names);
                    } else {
                        let alt_ids: std::collections::BTreeSet<_> =
                            alt.bindings().into_iter().collect();
                        for &missing in first_ids.difference(&alt_ids) {
                            let name = self.locals[missing.0 as usize].name.clone();
                            self.error(
                                codes::TYPE_MISMATCH,
                                alt.span,
                                format!("variable `{name}` is not bound in all patterns"),
                            );
                        }
                        for &extra in alt_ids.difference(&first_ids) {
                            let name = self.locals[extra.0 as usize].name.clone();
                            self.error(
                                codes::TYPE_MISMATCH,
                                alt.span,
                                format!("variable `{name}` is not bound in all patterns"),
                            );
                        }
                    }
                    alts.push(alt);
                }
                if !o.cases.is_empty() {
                    self.or_binds.pop();
                }
                PatKind::Or(alts)
            }
            syn::Pat::Slice(s) => {
                let (elem, fixed) = match self.shallow(expected) {
                    Ty::Array(t, n) => (*t, Some(n)),
                    Ty::Slice(t) => (*t, None),
                    Ty::Error => (Ty::Error, None),
                    other => {
                        let shown = self.show(&other);
                        self.error(
                            codes::TYPE_MISMATCH,
                            span,
                            format!("expected an array or slice, found `{shown}`"),
                        );
                        (Ty::Error, None)
                    }
                };
                let mut prefix = Vec::new();
                let mut suffix = Vec::new();
                let mut rest = None;
                let mut seen_rest = false;
                for e in &s.elems {
                    let rest_binding = match e {
                        syn::Pat::Rest(_) => Some(None),
                        syn::Pat::Ident(pi)
                            if matches!(
                                pi.subpat.as_ref().map(|(_, p)| p.as_ref()),
                                Some(syn::Pat::Rest(_))
                            ) =>
                        {
                            Some(Some(pi))
                        }
                        _ => None,
                    };
                    if let Some(binding) = rest_binding {
                        seen_rest = true;
                        if let Some(pi) = binding {
                            let rest_len =
                                fixed.map(|n| n.saturating_sub((s.elems.len() - 1) as u32));
                            let rest_ty = match rest_len {
                                Some(n) => Ty::Array(Box::new(elem.clone()), n),
                                None => Ty::Slice(Box::new(elem.clone())),
                            };
                            let name = pi.ident.unraw().to_string();
                            let by_ref = mode.or(Some(false));
                            let ty = Ty::Ref(by_ref.unwrap_or(false), Box::new(rest_ty.clone()));
                            let id = self.new_local(&name, ty, false, span);
                            self.bind_name(&name, id);
                            rest = Some(Box::new(Pat {
                                kind: PatKind::Binding {
                                    local: id,
                                    by_ref,
                                    sub: None,
                                },
                                ty: rest_ty,
                                span,
                            }));
                        } else {
                            rest = Some(Box::new(Pat {
                                kind: PatKind::Wild,
                                ty: Ty::Slice(Box::new(elem.clone())),
                                span,
                            }));
                        }
                        continue;
                    }
                    let q = self.pat_mode(e, &elem, mode);
                    if seen_rest {
                        suffix.push(q);
                    } else {
                        prefix.push(q);
                    }
                }
                if let Some(n) = fixed
                    && rest.is_none()
                    && prefix.len() as u32 != n
                {
                    self.error(
                        codes::TYPE_MISMATCH,
                        span,
                        format!(
                            "pattern has {} elements but the array has {n}",
                            prefix.len()
                        ),
                    );
                }
                PatKind::Slice {
                    prefix,
                    rest,
                    suffix,
                }
            }
            syn::Pat::Rest(_) => {
                self.error(
                    codes::UNSUPPORTED_PATTERN,
                    span,
                    "`..` is only allowed inside tuple, struct and slice patterns",
                );
                PatKind::Wild
            }
            _ => {
                self.error(codes::UNSUPPORTED_PATTERN, span, "unsupported pattern");
                PatKind::Wild
            }
        };
        Pat {
            kind,
            ty: expected.clone(),
            span,
        }
    }

    fn pat_lit(&mut self, e: &syn::Expr, expected: &Ty) -> Option<Lit> {
        let v = self.expr(e, Some(expected));
        if !self.vars.unify(&v.ty, expected) {
            self.mismatch(v.span, expected, &v.ty);
        }
        match v.kind {
            ExprKind::Lit(l) => Some(l),
            ExprKind::Const(id) => match self.cx.const_value(id) {
                Some((_, ConstValue::Int(n))) => Some(Lit::Int(n)),
                Some((_, ConstValue::Char(c))) => Some(Lit::Char(c)),
                Some((_, ConstValue::Float(f))) => Some(Lit::Float(f)),
                _ => None,
            },
            ExprKind::Error => None,
            _ => {
                self.error(
                    codes::UNSUPPORTED_PATTERN,
                    v.span,
                    "range bounds must be literals or constants",
                );
                None
            }
        }
    }

    /// Patterns for positional elements with an optional `..`.
    fn positional(
        &mut self,
        elems: &syn::punctuated::Punctuated<syn::Pat, syn::Token![,]>,
        tys: &[Ty],
        mode: Option<bool>,
        span: Span,
    ) -> Vec<(u32, Pat)> {
        let rest_at = elems.iter().position(|e| matches!(e, syn::Pat::Rest(_)));
        let n = tys.len();
        let given = elems.len() - rest_at.is_some() as usize;
        if (rest_at.is_none() && given != n) || given > n {
            self.error(
                codes::TYPE_MISMATCH,
                span,
                format!("this pattern has {given} fields, but the type has {n}"),
            );
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut idx = 0usize;
        for e in elems {
            if matches!(e, syn::Pat::Rest(_)) {
                idx += n - given;
                continue;
            }
            let p = self.pat_mode(e, &tys[idx], mode);
            out.push((idx as u32, p));
            idx += 1;
        }
        // Tuples need every position: fill skipped ones with `_`.
        let mut full = Vec::new();
        for (i, t) in tys.iter().enumerate() {
            match out.iter().position(|(j, _)| *j as usize == i) {
                Some(k) => full.push(out[k].clone()),
                None => full.push((
                    i as u32,
                    Pat {
                        kind: PatKind::Wild,
                        ty: t.clone(),
                        span,
                    },
                )),
            }
        }
        full
    }

    fn ident_as_path_pat(&mut self, name: &str, expected: &Ty, span: Span) -> Option<Pat> {
        if self.lookup_local(name).is_some() && !name.chars().next().is_some_and(char::is_uppercase)
        {
            return None;
        }
        let res = self
            .cx
            .res
            .lookup_name(self.module, name, crate::resolve_names::Ns::Value)?;
        match res {
            Res::Lang(Lang::None) => {}
            Res::Extern(crate::resolve_names::ExternRes::Variant(..)) => {}
            Res::Def(id) => match self.cx.def(id).kind {
                DefKind::Const => {}
                DefKind::Struct => {}
                DefKind::Variant => {}
                _ => return None,
            },
            _ => return None,
        }
        // Unit variants and structs against a reference: deref implicitly.
        let is_const = matches!(res, Res::Def(id) if self.cx.def(id).kind == DefKind::Const);
        if !is_const && let Ty::Ref(_, inner) = self.shallow(expected) {
            let sub = self.ident_as_path_pat(name, &inner, span)?;
            return Some(Pat {
                kind: PatKind::Deref(Box::new(sub)),
                ty: expected.clone(),
                span,
            });
        }
        let path: syn::Path = syn::parse_str(name).ok()?;
        Some(self.ctor_pat(&path, None, None, expected, None, span))
    }

    fn ctor_pat(
        &mut self,
        path: &syn::Path,
        tuple: Option<&syn::punctuated::Punctuated<syn::Pat, syn::Token![,]>>,
        strukt: Option<&syn::PatStruct>,
        expected: &Ty,
        mode: Option<bool>,
        span: Span,
    ) -> Pat {
        let wild = |ty: &Ty| Pat {
            kind: PatKind::Wild,
            ty: ty.clone(),
            span,
        };
        let segs: Vec<String> = path
            .segments
            .iter()
            .map(|s| s.ident.unraw().to_string())
            .collect();
        let target = if segs.len() == 1 && segs[0] == "Self" {
            self.self_ty.clone().map(ValueTarget::SelfCtor)
        } else {
            // Struct patterns may name a struct (type namespace).
            let ty_res = self
                .cx
                .res
                .resolve_segments(self.module, &segs, crate::resolve_names::Ns::Type)
                .filter(|pr| pr.consumed == segs.len())
                .and_then(|pr| match pr.res {
                    Res::Def(id) if self.cx.def(id).kind == DefKind::Struct => {
                        Some(ValueTarget::Res(pr.res))
                    }
                    _ => None,
                });
            ty_res.or_else(|| self.resolve_value_path(path, span))
        };
        let Some(target) = target else {
            return wild(expected);
        };
        // Language enums.
        if let ValueTarget::Res(Res::Lang(l)) = &target {
            let (variant, inner): (u32, Option<Ty>) = match l {
                Lang::None | Lang::Some => {
                    let inner = match self.shallow(expected) {
                        Ty::Option(t) => *t,
                        Ty::Error => Ty::Error,
                        _ => {
                            let t = self.vars.general();
                            if !self.vars.unify(expected, &Ty::Option(Box::new(t.clone()))) {
                                self.mismatch(span, expected, &Ty::Option(Box::new(t.clone())));
                            }
                            t
                        }
                    };
                    if *l == Lang::None {
                        (0, None)
                    } else {
                        (1, Some(inner))
                    }
                }
                Lang::Ok | Lang::Err => {
                    let (o, e) = match self.shallow(expected) {
                        Ty::Result(o, e) => (*o, *e),
                        Ty::Error => (Ty::Error, Ty::Error),
                        _ => {
                            let (o, e) = (self.vars.general(), self.vars.general());
                            let r = Ty::Result(Box::new(o.clone()), Box::new(e.clone()));
                            if !self.vars.unify(expected, &r) {
                                self.mismatch(span, expected, &r);
                            }
                            (o, e)
                        }
                    };
                    if *l == Lang::Ok {
                        (0, Some(o))
                    } else {
                        (1, Some(e))
                    }
                }
                Lang::CowBorrowed | Lang::CowOwned => {
                    let elem = match self.shallow(expected) {
                        Ty::Cow(t) => *t,
                        Ty::Error => Ty::Error,
                        _ => {
                            let t = self.vars.general();
                            let c = Ty::Cow(Box::new(t.clone()));
                            if !self.vars.unify(expected, &c) {
                                self.mismatch(span, expected, &c);
                            }
                            t
                        }
                    };
                    if *l == Lang::CowBorrowed {
                        (0, Some(Ty::Ref(false, Box::new(Ty::Slice(Box::new(elem))))))
                    } else {
                        (1, Some(Ty::Vec(Box::new(elem))))
                    }
                }
                _ => {
                    self.error(codes::UNSUPPORTED_PATTERN, span, "unsupported pattern path");
                    return wild(expected);
                }
            };
            let value = match (inner, tuple) {
                (Some(t), Some(elems)) => {
                    let ps = self.positional(elems, std::slice::from_ref(&t), mode, span);
                    ps.into_iter().next().map(|(_, p)| Box::new(p))
                }
                (None, None) => None,
                (Some(_), None) => {
                    self.error(
                        codes::UNSUPPORTED_PATTERN,
                        span,
                        "this variant has a field; write `Some(..)`",
                    );
                    None
                }
                (None, Some(_)) => {
                    self.error(codes::UNSUPPORTED_PATTERN, span, "`None` has no fields");
                    None
                }
            };
            return Pat {
                kind: PatKind::LangVariant { variant, value },
                ty: expected.clone(),
                span,
            };
        }
        let (ty, variant) = match target {
            ValueTarget::SelfCtor(t) => (t, 0),
            ValueTarget::Res(Res::Def(id)) => match self.cx.def(id).kind {
                DefKind::Struct => (self.adt_ty(id), 0),
                DefKind::Variant => {
                    let ItemNode::Variant { index } = self.cx.def(id).node else {
                        return wild(expected);
                    };
                    let parent = self.cx.def(id).parent.expect("enum");
                    (self.adt_ty(parent), index)
                }
                DefKind::Const => {
                    let Some((cty, value)) = self.cx.const_value(id) else {
                        return wild(expected);
                    };
                    if !self.vars.unify(&cty, expected) {
                        self.mismatch(span, expected, &cty);
                    }
                    let lit = match value {
                        ConstValue::Int(n) => Lit::Int(n),
                        ConstValue::Bool(b) => Lit::Bool(b),
                        ConstValue::Char(c) => Lit::Char(c),
                        ConstValue::Float(f) => Lit::Float(f),
                        ConstValue::Str(s) => Lit::Str(s),
                        _ => {
                            self.error(
                                codes::UNSUPPORTED_PATTERN,
                                span,
                                "only scalar constants can be used as patterns",
                            );
                            return wild(expected);
                        }
                    };
                    return Pat {
                        kind: PatKind::Lit(lit),
                        ty: expected.clone(),
                        span,
                    };
                }
                _ => {
                    self.error(
                        codes::UNSUPPORTED_PATTERN,
                        span,
                        "expected a struct, variant or constant",
                    );
                    return wild(expected);
                }
            },
            ValueTarget::ExternVariant(t, v) => (t, v),
            _ => {
                self.error(codes::UNSUPPORTED_PATTERN, span, "unsupported pattern path");
                return wild(expected);
            }
        };
        if !self.vars.unify(&ty, expected) {
            self.mismatch(span, expected, &ty);
            return wild(expected);
        }
        let fields: Vec<FieldDef> = match &ty {
            Ty::Adt(_) | Ty::Generic(..) => match self.cx.adt_of(&ty) {
                Some(a) => a.variants[variant as usize].fields.clone(),
                None => return wild(expected),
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
        let sub = if let Some(elems) = tuple {
            let tys: Vec<Ty> = fields.iter().map(|f| f.ty.clone()).collect();
            self.positional(elems, &tys, mode, span)
                .into_iter()
                .filter(|(_, p)| !matches!(p.kind, PatKind::Wild))
                .collect()
        } else if let Some(s) = strukt {
            let mut out = Vec::new();
            for fp in &s.fields {
                let name = match &fp.member {
                    syn::Member::Named(n) => n.unraw().to_string(),
                    syn::Member::Unnamed(i) => i.index.to_string(),
                };
                match fields.iter().position(|f| f.name == name) {
                    Some(i) => {
                        let p = self.pat_mode(&fp.pat, &fields[i].ty, mode);
                        out.push((i as u32, p));
                    }
                    None => self.error(
                        codes::NO_FIELD,
                        self.span(&fp.member),
                        format!("no field `{name}`"),
                    ),
                }
            }
            if s.rest.is_none() && out.len() < fields.len() {
                let missing: Vec<&str> = fields
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !out.iter().any(|(j, _)| *j as usize == *i))
                    .map(|(_, f)| f.name.as_str())
                    .collect();
                self.error(
                    codes::MISSING_FIELD,
                    span,
                    format!(
                        "pattern does not mention field(s) {}; add `..` to ignore them",
                        missing.join(", ")
                    ),
                );
            }
            out
        } else {
            if !fields.is_empty() {
                self.error(
                    codes::UNSUPPORTED_PATTERN,
                    span,
                    "this variant has fields; match them or use `(..)` / `{ .. }`",
                );
            }
            Vec::new()
        };
        Pat {
            kind: PatKind::Adt {
                variant,
                fields: sub,
            },
            ty: expected.clone(),
            span,
        }
    }
}

fn is_lit_str_pat(p: &syn::Pat) -> bool {
    matches!(p, syn::Pat::Lit(l) if matches!(l.lit, syn::Lit::Str(_)))
}
