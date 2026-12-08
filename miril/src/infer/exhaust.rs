//! Exhaustiveness of `match` (a compile error, as in Rust).
//!
//! A pattern-matrix usefulness check: for the matrix of arm patterns
//! (guarded arms excluded) it searches for a value no row matches and
//! reports it as a witness (`Some(_)`, `i32::MIN..=-1`, `[_, _, ..]`).

use super::expr::FnCx;
use crate::diag::{Diagnostic, Span, codes};
use crate::resolve_names::IntTy;
use crate::thir::*;

/// Constructor of a value in one column.
#[derive(Clone, Debug, PartialEq)]
enum Ctor {
    /// The only constructor of a struct, tuple, reference or `()`.
    Single,
    /// Enum / `Option` / `Result` variant, or `false` (0) / `true` (1).
    Variant(u32),
    /// Inclusive integer / char interval.
    Range(i128, i128),
    /// Array or slice of this length; `true` = "this length or longer".
    Len(usize, bool),
}

#[derive(Clone, Debug)]
enum P {
    Wild,
    Ctor(Ctor, Vec<P>),
    /// Integer / char range (literal = one-element range).
    Range(i128, i128),
    Slice {
        prefix: Vec<P>,
        rest: bool,
        suffix: Vec<P>,
    },
    /// A literal of a type whose values are not enumerated (floats, strings).
    Opaque,
}

/// Witness of a missing value.
#[derive(Clone, Debug)]
enum W {
    Wild,
    Ctor(Ctor, Vec<W>),
}

const CHAR_GAP: (i128, i128) = (0xD800, 0xDFFF);

impl FnCx<'_, '_> {
    /// Report every non-exhaustive `match` in `e` (after types are resolved).
    pub(crate) fn check_matches(&mut self, e: &Expr) {
        walk(e, &mut |x| {
            if let ExprKind::Match { scrutinee, arms } = &x.kind {
                self.check_match(&scrutinee.ty, arms, x.span);
            }
        });
    }

    fn check_match(&mut self, ty: &Ty, arms: &[Arm], span: Span) {
        if ty.contains_error() || arms.iter().any(|a| a.pat.ty.contains_error()) {
            return;
        }
        let mut rows = Vec::new();
        for arm in arms.iter().filter(|a| a.guard.is_none()) {
            for p in self.lower_pat(&arm.pat) {
                rows.push(vec![p]);
            }
        }
        if let Some(w) = self.missing(rows, &[ty.clone()]) {
            let shown = self.show_witness(&w[0], ty);
            let shown_ty = self.show(ty);
            self.cx.diags.push(
                Diagnostic::error(
                    codes::NON_EXHAUSTIVE,
                    span,
                    format!("non-exhaustive patterns: `{shown}` not covered"),
                )
                .note(format!("the matched value is of type `{shown_ty}`"))
                .help(format!(
                    "add an arm for `{shown}`, or a `_ => ..` arm that handles every other value"
                )),
            );
        }
    }

    /// Whether `pat` alone matches every value of its type.
    pub(crate) fn pattern_is_irrefutable(&mut self, pat: &Pat) -> bool {
        if pat.ty.contains_error() {
            return true;
        }
        let rows = self.lower_pat(pat).into_iter().map(|p| vec![p]).collect();
        self.missing(rows, &[pat.ty.clone()]).is_none()
    }

    // ------------------------------------------------------------ lowering

    /// One `P` per alternative of an or-pattern.
    fn lower_pat(&mut self, pat: &Pat) -> Vec<P> {
        let ty = self.shallow(&pat.ty);
        match &pat.kind {
            PatKind::Wild => vec![P::Wild],
            PatKind::Binding { sub: None, .. } => vec![P::Wild],
            PatKind::Binding { sub: Some(s), .. } => self.lower_pat(s),
            PatKind::Lit(l) => vec![match l {
                Lit::Bool(b) => P::Ctor(Ctor::Variant(*b as u32), Vec::new()),
                Lit::Int(n) if matches!(ty, Ty::Int(_)) => P::Range(*n, *n),
                Lit::Char(c) => P::Range(*c as i128, *c as i128),
                Lit::Unit => P::Wild,
                _ => P::Opaque,
            }],
            PatKind::Range { lo, hi, inclusive } => {
                let Some((min, max)) = domain(&ty) else {
                    return vec![P::Opaque];
                };
                let key = |l: &Lit| match l {
                    Lit::Int(n) => Some(*n),
                    Lit::Char(c) => Some(*c as i128),
                    _ => None,
                };
                let lo = lo.as_ref().and_then(key).unwrap_or(min);
                let hi = match hi.as_ref().and_then(key) {
                    Some(h) if *inclusive => h,
                    Some(h) => h - 1,
                    None => max,
                };
                if lo > hi {
                    return Vec::new();
                }
                vec![P::Range(lo, hi)]
            }
            PatKind::Tuple(ps) => self
                .product(ps.iter().collect())
                .into_iter()
                .map(|f| P::Ctor(Ctor::Single, f))
                .collect(),
            PatKind::Adt { variant, fields } => {
                let ctor = self.adt_ctor(&ty, *variant);
                let n = self.ctor_field_tys(&ty, &ctor).len();
                let mut slots: Vec<Option<&Pat>> = vec![None; n];
                for (i, p) in fields {
                    if let Some(s) = slots.get_mut(*i as usize) {
                        *s = Some(p);
                    }
                }
                self.product_opt(slots)
                    .into_iter()
                    .map(|f| P::Ctor(ctor.clone(), f))
                    .collect()
            }
            PatKind::LangVariant { variant, value } => {
                let n = self.ctor_field_tys(&ty, &Ctor::Variant(*variant)).len();
                let slots: Vec<Option<&Pat>> = match value {
                    Some(v) if n == 1 => vec![Some(v)],
                    _ => vec![None; n],
                };
                self.product_opt(slots)
                    .into_iter()
                    .map(|f| P::Ctor(Ctor::Variant(*variant), f))
                    .collect()
            }
            PatKind::Deref(inner) => self
                .lower_pat(inner)
                .into_iter()
                .map(|p| P::Ctor(Ctor::Single, vec![p]))
                .collect(),
            PatKind::Slice {
                prefix,
                rest,
                suffix,
            } => {
                let pre = self.product(prefix.iter().collect());
                let suf = self.product(suffix.iter().collect());
                let mut out = Vec::new();
                for p in &pre {
                    for s in &suf {
                        out.push(P::Slice {
                            prefix: p.clone(),
                            rest: rest.is_some(),
                            suffix: s.clone(),
                        });
                    }
                }
                out
            }
            PatKind::Or(ps) => ps.iter().flat_map(|p| self.lower_pat(p)).collect(),
        }
    }

    /// Cartesian product of the alternatives of each pattern.
    fn product(&mut self, ps: Vec<&Pat>) -> Vec<Vec<P>> {
        self.product_opt(ps.into_iter().map(Some).collect())
    }

    fn product_opt(&mut self, ps: Vec<Option<&Pat>>) -> Vec<Vec<P>> {
        let mut out: Vec<Vec<P>> = vec![Vec::new()];
        for p in ps {
            let alts = match p {
                Some(p) => self.lower_pat(p),
                None => vec![P::Wild],
            };
            let mut next = Vec::with_capacity(out.len() * alts.len());
            for prefix in &out {
                for a in &alts {
                    let mut v = prefix.clone();
                    v.push(a.clone());
                    next.push(v);
                }
            }
            out = next;
            if out.len() > 4096 {
                // Pathological or-pattern blow-up: give up precision, never
                // report a false error.
                return vec![Vec::new()];
            }
        }
        out
    }

    fn adt_ctor(&mut self, ty: &Ty, variant: u32) -> Ctor {
        match ty {
            Ty::Adt(_) | Ty::Generic(..) => match self.cx.adt_of(ty) {
                Some(a) if a.kind == AdtKind::Enum => Ctor::Variant(variant),
                _ => Ctor::Single,
            },
            Ty::Extern(x) => match x.desc.kind {
                mirui_schema::api::TypeKind::Enum { .. } => Ctor::Variant(variant),
                _ => Ctor::Single,
            },
            _ => Ctor::Single,
        }
    }

    // ------------------------------------------------------------ constructors

    /// Every constructor of `ty`, or `None` when its values are not enumerated.
    fn all_ctors(&mut self, ty: &Ty, heads: &[&P]) -> Option<Vec<Ctor>> {
        match ty {
            Ty::Bool => Some(vec![Ctor::Variant(0), Ctor::Variant(1)]),
            Ty::Unit | Ty::Tuple(_) | Ty::Ref(..) => Some(vec![Ctor::Single]),
            Ty::Option(_) | Ty::Result(..) | Ty::Cow(_) => {
                Some(vec![Ctor::Variant(0), Ctor::Variant(1)])
            }
            Ty::Adt(_) | Ty::Generic(..) => {
                let a = self.cx.adt_of(ty)?;
                Some(match a.kind {
                    AdtKind::Enum => (0..a.variants.len() as u32).map(Ctor::Variant).collect(),
                    _ => vec![Ctor::Single],
                })
            }
            Ty::Extern(x) => match x.desc.kind {
                mirui_schema::api::TypeKind::Enum { variants } => {
                    Some((0..variants.len() as u32).map(Ctor::Variant).collect())
                }
                mirui_schema::api::TypeKind::Struct { .. } => Some(vec![Ctor::Single]),
                _ => None,
            },
            Ty::Int(_) | Ty::Char => {
                let (min, max) = domain(ty)?;
                let mut cuts = vec![min, max + 1];
                if matches!(ty, Ty::Char) {
                    cuts.extend([CHAR_GAP.0, CHAR_GAP.1 + 1]);
                }
                for h in heads {
                    if let P::Range(lo, hi) = h {
                        cuts.push(*lo);
                        cuts.push(hi + 1);
                    }
                }
                cuts.sort_unstable();
                cuts.dedup();
                Some(
                    cuts.windows(2)
                        .map(|w| (w[0], w[1] - 1))
                        .filter(|(lo, hi)| {
                            !(matches!(ty, Ty::Char) && *lo >= CHAR_GAP.0 && *hi <= CHAR_GAP.1)
                        })
                        .map(|(lo, hi)| Ctor::Range(lo, hi))
                        .collect(),
                )
            }
            Ty::Array(_, n) => Some(vec![Ctor::Len(*n as usize, false)]),
            Ty::Slice(_) => {
                let mut max = 0;
                for h in heads {
                    if let P::Slice { prefix, suffix, .. } = h {
                        max = max.max(prefix.len() + suffix.len());
                    }
                }
                let mut v: Vec<Ctor> = (0..=max).map(|n| Ctor::Len(n, false)).collect();
                v.push(Ctor::Len(max + 1, true));
                Some(v)
            }
            _ => None,
        }
    }

    fn ctor_field_tys(&mut self, ty: &Ty, c: &Ctor) -> Vec<Ty> {
        match (ty, c) {
            (Ty::Tuple(ts), _) => ts.clone(),
            (Ty::Ref(_, t), _) => vec![t.as_ref().clone()],
            (Ty::Option(t), Ctor::Variant(1)) => vec![t.as_ref().clone()],
            (Ty::Result(t, _), Ctor::Variant(0)) => vec![t.as_ref().clone()],
            (Ty::Result(_, e), Ctor::Variant(1)) => vec![e.as_ref().clone()],
            (Ty::Cow(t), Ctor::Variant(0)) => vec![Ty::Ref(false, Box::new(Ty::Slice(t.clone())))],
            (Ty::Cow(t), Ctor::Variant(1)) => vec![Ty::Vec(t.clone())],
            (Ty::Adt(_) | Ty::Generic(..), c) => {
                let v = match c {
                    Ctor::Variant(v) => *v as usize,
                    _ => 0,
                };
                self.cx
                    .adt_of(ty)
                    .as_ref()
                    .and_then(|a| a.variants.get(v))
                    .map(|v| v.fields.iter().map(|f| f.ty.clone()).collect())
                    .unwrap_or_default()
            }
            (Ty::Extern(x), c) => {
                let descs: &[mirui_schema::api::FieldDesc] = match (x.desc.kind, c) {
                    (mirui_schema::api::TypeKind::Struct { fields, .. }, _) => fields,
                    (mirui_schema::api::TypeKind::Enum { variants }, Ctor::Variant(v)) => {
                        variants.get(*v as usize).map_or(&[], |v| v.fields)
                    }
                    _ => &[],
                };
                descs
                    .iter()
                    .map(|d| self.cx.ty_from_ref(&d.ty, Span::default()))
                    .collect()
            }
            (Ty::Array(t, _) | Ty::Slice(t), Ctor::Len(n, _)) => vec![t.as_ref().clone(); *n],
            _ => Vec::new(),
        }
    }

    /// Row `row` specialised to constructor `c` of arity `arity`.
    fn specialize(row: &[P], c: &Ctor, arity: usize) -> Option<Vec<P>> {
        let (head, rest) = row.split_first()?;
        let mut out: Vec<P> = match (head, c) {
            (P::Wild, _) => vec![P::Wild; arity],
            (P::Ctor(c2, ps), _) if c2 == c => ps.clone(),
            (P::Ctor(Ctor::Single, ps), Ctor::Len(..)) => ps.clone(),
            (P::Range(lo, hi), Ctor::Range(a, b)) if lo <= a && b <= hi => Vec::new(),
            (
                P::Slice {
                    prefix,
                    rest: has_rest,
                    suffix,
                },
                Ctor::Len(n, _),
            ) => {
                let fixed = prefix.len() + suffix.len();
                if (*has_rest && *n >= fixed) || (!*has_rest && *n == fixed) {
                    let mut v = prefix.clone();
                    v.extend(std::iter::repeat_n(P::Wild, n - fixed));
                    v.extend(suffix.iter().cloned());
                    v
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        out.extend(rest.iter().cloned());
        Some(out)
    }

    /// A value vector (one per column of `tys`) no row matches.
    fn missing(&mut self, rows: Vec<Vec<P>>, tys: &[Ty]) -> Option<Vec<W>> {
        let Some((ty, rest_tys)) = tys.split_first() else {
            return rows.is_empty().then(Vec::new);
        };
        let ty = self.shallow(ty);
        if matches!(ty, Ty::Never) {
            return None;
        }
        let heads: Vec<&P> = rows.iter().filter_map(|r| r.first()).collect();
        let any_ctor = heads.iter().any(|h| !matches!(h, P::Wild | P::Opaque));
        let ctors = if any_ctor {
            self.all_ctors(&ty, &heads)
        } else {
            None
        };
        let Some(ctors) = ctors else {
            // Only wildcards (or values that cannot be enumerated) decide.
            let default: Vec<Vec<P>> = rows
                .iter()
                .filter(|r| matches!(r[0], P::Wild))
                .map(|r| r[1..].to_vec())
                .collect();
            return self.missing(default, rest_tys).map(|mut w| {
                w.insert(0, W::Wild);
                w
            });
        };
        for c in ctors {
            let field_tys = self.ctor_field_tys(&ty, &c);
            let arity = field_tys.len();
            let sub: Vec<Vec<P>> = rows
                .iter()
                .filter_map(|r| Self::specialize(r, &c, arity))
                .collect();
            let mut all = field_tys;
            all.extend(rest_tys.iter().cloned());
            if let Some(mut w) = self.missing(sub, &all) {
                let rest = w.split_off(arity);
                let mut out = vec![W::Ctor(c, w)];
                out.extend(rest);
                return Some(out);
            }
        }
        None
    }

    // ------------------------------------------------------------ display

    fn show_witness(&mut self, w: &W, ty: &Ty) -> String {
        let ty = self.shallow(ty);
        let W::Ctor(c, fields) = w else {
            return "_".into();
        };
        let tys = self.ctor_field_tys(&ty, c);
        let mut parts = Vec::new();
        for (f, t) in fields.iter().zip(tys.iter()) {
            parts.push(self.show_witness(f, t));
        }
        let all_wild = fields.iter().all(|f| matches!(f, W::Wild));
        match (&ty, c) {
            (Ty::Bool, Ctor::Variant(v)) => (if *v == 1 { "true" } else { "false" }).into(),
            (Ty::Option(_), Ctor::Variant(0)) => "None".into(),
            (Ty::Option(_), Ctor::Variant(_)) => format!("Some({})", parts.join(", ")),
            (Ty::Result(..), Ctor::Variant(0)) => format!("Ok({})", parts.join(", ")),
            (Ty::Result(..), Ctor::Variant(_)) => format!("Err({})", parts.join(", ")),
            (Ty::Cow(_), Ctor::Variant(0)) => format!("Cow::Borrowed({})", parts.join(", ")),
            (Ty::Cow(_), Ctor::Variant(_)) => format!("Cow::Owned({})", parts.join(", ")),
            (Ty::Unit, _) => "()".into(),
            (Ty::Tuple(_), _) => format!("({})", parts.join(", ")),
            (Ty::Ref(..), _) => format!("&{}", parts.join(", ")),
            (Ty::Int(_) | Ty::Char, Ctor::Range(lo, hi)) => {
                let show = |n: i128| match &ty {
                    Ty::Char => format!("{:?}", char::from_u32(n as u32).unwrap_or('?')),
                    Ty::Int(k) => {
                        let (min, max) = k.range();
                        if n == min && n != 0 {
                            format!("{}::MIN", k.name())
                        } else if n == max {
                            format!("{}::MAX", k.name())
                        } else {
                            n.to_string()
                        }
                    }
                    _ => n.to_string(),
                };
                if lo == hi {
                    show(*lo)
                } else {
                    format!("{}..={}", show(*lo), show(*hi))
                }
            }
            (Ty::Array(..) | Ty::Slice(_), Ctor::Len(_, open)) => {
                if *open {
                    parts.push("..".into());
                }
                format!("[{}]", parts.join(", "))
            }
            (Ty::Adt(_) | Ty::Generic(..), c) => {
                let Some(a) = self.cx.adt_of(&ty) else {
                    return "_".into();
                };
                let v = match c {
                    Ctor::Variant(v) => *v as usize,
                    _ => 0,
                };
                let Some(var) = a.variants.get(v) else {
                    return "_".into();
                };
                let name = if a.kind == AdtKind::Enum {
                    format!("{}::{}", a.name, var.name)
                } else {
                    a.name.clone()
                };
                let tuple_like = var.fields.iter().all(|f| f.name.parse::<u32>().is_ok());
                if var.fields.is_empty() {
                    name
                } else if tuple_like {
                    format!("{name}({})", parts.join(", "))
                } else if all_wild {
                    format!("{name} {{ .. }}")
                } else {
                    let named: Vec<String> = var
                        .fields
                        .iter()
                        .zip(parts.iter())
                        .map(|(f, p)| format!("{}: {p}", f.name))
                        .collect();
                    format!("{name} {{ {} }}", named.join(", "))
                }
            }
            (Ty::Extern(x), Ctor::Variant(v)) => match x.desc.kind {
                mirui_schema::api::TypeKind::Enum { variants } => {
                    let var = &variants[*v as usize];
                    if var.fields.is_empty() {
                        format!("{}::{}", x.desc.name, var.name)
                    } else {
                        format!("{}::{}(..)", x.desc.name, var.name)
                    }
                }
                _ => "_".into(),
            },
            _ => "_".into(),
        }
    }
}

/// Value domain of an integer or `char` type.
fn domain(ty: &Ty) -> Option<(i128, i128)> {
    match ty {
        Ty::Int(k) if !matches!(k, IntTy::I128 | IntTy::U128) => Some(k.range()),
        Ty::Char => Some((0, 0x10FFFF)),
        _ => None,
    }
}

/// Visit `e` and every expression nested in it.
fn walk(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    f(e);
    let mut go = |x: &Expr| walk(x, f);
    match &e.kind {
        ExprKind::Lit(_)
        | ExprKind::Local(_)
        | ExprKind::Const(_)
        | ExprKind::Static(_)
        | ExprKind::FnPtr(_)
        | ExprKind::Continue(_)
        | ExprKind::Trap(_, None)
        | ExprKind::ComponentRow { .. }
        | ExprKind::HasComponent { .. }
        | ExprKind::ResourceRow { .. }
        | ExprKind::ModuleEvent(_)
        | ExprKind::ModelHandle(_)
        | ExprKind::Error => {}
        ExprKind::Query { body, .. } => go(body),
        ExprKind::Ui(tree) => tree.exprs().into_iter().for_each(go),
        ExprKind::Trap(_, Some(a))
        | ExprKind::Unary(_, a)
        | ExprKind::Cast(a)
        | ExprKind::Field(a, _)
        | ExprKind::Deref(a)
        | ExprKind::Ref(_, a)
        | ExprKind::Unsize(a)
        | ExprKind::Repeat(a, _)
        | ExprKind::VariantIndex(a)
        | ExprKind::Len(a) => go(a),
        ExprKind::Binary(_, a, b)
        | ExprKind::Logic(_, a, b)
        | ExprKind::Assign(a, b)
        | ExprKind::AssignOp(_, a, b)
        | ExprKind::Index(a, b)
        | ExprKind::VecRepeat(a, b) => {
            go(a);
            go(b);
        }
        ExprKind::Call { callee, args } => {
            if let Callee::Indirect(c) = callee {
                go(c);
            }
            args.iter().for_each(&mut go);
        }
        ExprKind::SubSlice {
            base, start, end, ..
        } => {
            go(base);
            if let Some(s) = start {
                go(s);
            }
            if let Some(s) = end {
                go(s);
            }
        }
        ExprKind::Adt { fields: xs, .. }
        | ExprKind::Tuple(xs)
        | ExprKind::Command { args: xs, .. }
        | ExprKind::Array(xs)
        | ExprKind::VecLit(xs) => xs.iter().for_each(&mut go),
        ExprKind::LangVariant { value, .. } => {
            if let Some(v) = value {
                go(v);
            }
        }
        ExprKind::Block(b) => {
            for s in &b.stmts {
                match s {
                    Stmt::Let {
                        init, otherwise, ..
                    } => {
                        if let Some(i) = init {
                            go(i);
                        }
                        if let Some(o) = otherwise {
                            go(o);
                        }
                    }
                    Stmt::Expr(x) => go(x),
                }
            }
            if let Some(t) = &b.tail {
                go(t);
            }
        }
        ExprKind::If {
            cond,
            then,
            otherwise,
        } => {
            go(cond);
            go(then);
            if let Some(o) = otherwise {
                go(o);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            go(scrutinee);
            for a in arms {
                if let Some(g) = &a.guard {
                    go(g);
                }
                go(&a.body);
            }
        }
        ExprKind::Loop { body, .. } => go(body),
        ExprKind::Break { value, .. } | ExprKind::Return(value) => {
            if let Some(v) = value {
                go(v);
            }
        }
    }
}
