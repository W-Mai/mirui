//! Generic structs, enums and impls, and const generic parameters, by
//! compile-time monomorphization.
//!
//! Generic functions are instantiated per concrete use (see
//! [`Cx::instance_with_rows`]); this module extends the same mechanism to types:
//!
//! * a generic struct or enum is described once, as a template whose
//!   generic parameters are [`Ty::Param`]; a use at arguments is a
//!   [`Ty::Generic`] whose fields are the template's with the arguments
//!   substituted;
//! * the parameters of an `impl<T> Foo<T>` are generic parameters of each of
//!   its methods, bound by the receiver or the `Self` type of the call;
//! * a const generic argument is a [`Ty::ConstArg`], and `[T; N]` with a
//!   length still to be inferred is a [`Ty::ArrayParam`];
//! * the output names each type instance as a struct or enum of its own, so
//!   the code generator sees only plain [`Ty::Adt`]s.

use std::collections::HashMap;
use syn::ext::IdentExt;

use crate::diag::{FileId, Span, codes};
use crate::hir::{DefId, DefKind, ItemNode};
use crate::thir::{
    AdtDef, Arm, Block, Callee, Expr, ExprKind, FnId, Lit, LocalId, Pat, PatKind, Program, Stmt, Ty,
};

use super::Cx;
use super::expr::{FnCx, mk};
use super::unify::Vars;

/// First id of an instance of a generic struct or enum in the output.
const INSTANCE_BASE: u32 = 0xE000_0000;

/// One generic parameter (lifetimes are not parameters here).
#[derive(Clone)]
pub(crate) struct GenericParam {
    pub name: String,
    /// The type of a const parameter.
    pub konst: Option<syn::Type>,
}

/// Per-crate state of monomorphization.
#[derive(Default)]
pub(crate) struct MonoState {
    /// Types of the const parameters in each generic scope, parallel to
    /// `Cx::generic_scopes`.
    const_tys: Vec<HashMap<String, Ty>>,
    /// The item whose parameters each generic scope binds, parallel to
    /// `Cx::generic_scopes`.
    pub(crate) scope_items: Vec<DefId>,
    /// Bounds, impl selection and the check of generic definitions.
    pub(crate) traits: super::traits::TraitState,
}

pub(crate) fn own_generics(node: &ItemNode) -> Option<&syn::Generics> {
    match node {
        ItemNode::Fn { sig, .. } => Some(&sig.generics),
        ItemNode::Struct(s) => Some(&s.generics),
        ItemNode::Enum { item, .. } => Some(&item.generics),
        ItemNode::Impl { generics, .. } | ItemNode::Trait { generics, .. } => Some(generics),
        _ => None,
    }
}

fn params_in(generics: &syn::Generics, out: &mut Vec<GenericParam>) {
    for p in &generics.params {
        match p {
            syn::GenericParam::Type(t) => out.push(GenericParam {
                name: t.ident.unraw().to_string(),
                konst: None,
            }),
            syn::GenericParam::Const(c) => out.push(GenericParam {
                name: c.ident.unraw().to_string(),
                konst: Some(c.ty.clone()),
            }),
            syn::GenericParam::Lifetime(_) => {}
        }
    }
}

/// Replace [`Ty::Param`] `i` with `args[i]`.
pub(crate) fn subst(ty: &Ty, args: &[Ty]) -> Ty {
    let s = |t: &Ty| subst(t, args);
    match ty {
        Ty::Param(i) => args.get(*i as usize).cloned().unwrap_or(Ty::Error),
        Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(s).collect()),
        Ty::Generic(id, ts) => Ty::Generic(*id, ts.iter().map(s).collect()),
        Ty::Model(m) => Ty::Model(crate::thir::ModelTy {
            args: m.args.iter().map(s).collect(),
            ..m.clone()
        }),
        Ty::Array(t, n) => Ty::Array(Box::new(s(t)), *n),
        Ty::ArrayParam(t, n) => match s(n) {
            Ty::ConstArg(n) => match u32::try_from(n) {
                Ok(n) => Ty::Array(Box::new(s(t)), n),
                Err(_) => Ty::Error,
            },
            n => Ty::ArrayParam(Box::new(s(t)), Box::new(n)),
        },
        Ty::Slice(t) => Ty::Slice(Box::new(s(t))),
        Ty::Ref(m, t) => Ty::Ref(*m, Box::new(s(t))),
        Ty::Option(t) => Ty::Option(Box::new(s(t))),
        Ty::Vec(t) => Ty::Vec(Box::new(s(t))),
        Ty::Cow(t) => Ty::Cow(Box::new(s(t))),
        Ty::Signal(t) => Ty::Signal(Box::new(s(t))),
        Ty::ModelList(t, h) => Ty::ModelList(Box::new(s(t)), *h),
        Ty::ModelMap(k, v, h) => Ty::ModelMap(Box::new(s(k)), Box::new(s(v)), *h),
        Ty::ModelSet(k, h) => Ty::ModelSet(Box::new(s(k)), *h),
        Ty::Range(t, i) => Ty::Range(Box::new(s(t)), *i),
        Ty::Result(a, b) => Ty::Result(Box::new(s(a)), Box::new(s(b))),
        Ty::FnPtr(ps, r) => Ty::FnPtr(ps.iter().map(s).collect(), Box::new(s(r))),
        other => other.clone(),
    }
}

/// `true` when an impl for `pattern` (generic parameters match anything)
/// applies to `ty`; inference variables inside `ty`'s arguments match too.
pub(crate) fn impl_matches(pattern: &Ty, ty: &Ty) -> bool {
    fn go(p: &Ty, t: &Ty, inner: bool) -> bool {
        match (p, t) {
            (Ty::Param(_), _) => inner,
            (_, Ty::Infer(_)) => inner,
            (Ty::Generic(a, xs), Ty::Generic(b, ys)) => {
                a == b && xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| go(x, y, true))
            }
            (Ty::Model(a), Ty::Model(b)) => {
                a.namespace == b.namespace
                    && a.desc.name == b.desc.name
                    && a.prepared == b.prepared
                    && a.args.len() == b.args.len()
                    && a.args.iter().zip(&b.args).all(|(x, y)| go(x, y, true))
            }
            (Ty::Tuple(xs), Ty::Tuple(ys)) => {
                xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| go(x, y, inner))
            }
            (Ty::ArrayParam(x, _), Ty::Array(y, _) | Ty::ArrayParam(y, _)) => go(x, y, inner),
            (Ty::Array(x, n), Ty::Array(y, m)) => n == m && go(x, y, inner),
            (Ty::Ref(m1, x), Ty::Ref(m2, y)) => m1 == m2 && go(x, y, inner),
            (Ty::Slice(x), Ty::Slice(y))
            | (Ty::Option(x), Ty::Option(y))
            | (Ty::Vec(x), Ty::Vec(y))
            | (Ty::Cow(x), Ty::Cow(y))
            | (Ty::Signal(x), Ty::Signal(y)) => go(x, y, inner),
            (Ty::ModelList(x, h1), Ty::ModelList(y, h2)) => h1 == h2 && go(x, y, inner),
            (Ty::ModelMap(k1, v1, h1), Ty::ModelMap(k2, v2, h2)) => {
                h1 == h2 && go(k1, k2, inner) && go(v1, v2, inner)
            }
            (Ty::ModelSet(k1, h1), Ty::ModelSet(k2, h2)) => h1 == h2 && go(k1, k2, inner),
            (Ty::Result(a, b), Ty::Result(c, d)) => go(a, c, inner) && go(b, d, inner),
            _ => p == t,
        }
    }
    go(pattern, ty, false)
}

impl Cx<'_> {
    /// Generic parameters of `item`: for an item of a generic impl or
    /// trait, the impl's or trait's parameters first, then the item's own.
    pub(crate) fn params_of(&self, item: DefId) -> Vec<GenericParam> {
        let def = self.krate.def(item);
        let mut out = Vec::new();
        if matches!(def.kind, DefKind::Fn | DefKind::Const | DefKind::AssocTy)
            && let Some(parent) = def.parent
            && let Some(g) = own_generics(&self.krate.def(parent).node)
            && matches!(self.krate.def(parent).kind, DefKind::Impl | DefKind::Trait)
        {
            params_in(g, &mut out);
        }
        if let Some(g) = own_generics(&def.node) {
            params_in(g, &mut out);
        }
        out
    }

    /// `true` for a struct or enum with type or const parameters.
    pub(crate) fn is_generic_adt(&self, id: DefId) -> bool {
        matches!(self.krate.def(id).kind, DefKind::Struct | DefKind::Enum)
            && !self.params_of(id).is_empty()
    }

    /// The scope binding the generic parameters of `item` to `args`, and the
    /// types of its const parameters.
    pub(crate) fn push_generic_scope(&mut self, item: DefId, args: &[Ty]) {
        let params = self.params_of(item);
        let def = self.krate.def(item);
        let mut const_tys = HashMap::new();
        for p in &params {
            if let Some(t) = &p.konst {
                let ty = self.lower_ty(def.module, None, t, def.file, None);
                const_tys.insert(p.name.clone(), ty);
            }
        }
        let scope = params
            .into_iter()
            .map(|p| p.name)
            .zip(args.iter().cloned())
            .collect();
        self.generic_scopes.push(scope);
        self.mono.const_tys.push(const_tys);
        self.mono.scope_items.push(item);
    }

    pub(crate) fn pop_generic_scope(&mut self) {
        self.generic_scopes.pop();
        self.mono.const_tys.pop();
        self.mono.scope_items.pop();
    }

    /// Run `f` with the generic parameters of `item` as [`Ty::Param`]s: the
    /// scope in which templates (generic struct fields, impl self types)
    /// are lowered.
    pub(crate) fn with_param_scope<R>(&mut self, item: DefId, f: impl FnOnce(&mut Self) -> R) -> R {
        let params: Vec<Ty> = (0..self.params_of(item).len() as u32)
            .map(Ty::Param)
            .collect();
        self.with_generics(item, &params, f)
    }

    /// The type of a generic struct or enum inside its own definition.
    pub(crate) fn template_ty(&self, id: DefId) -> Ty {
        if self.is_generic_adt(id) {
            let n = self.params_of(id).len() as u32;
            Ty::Generic(id, (0..n).map(Ty::Param).collect())
        } else {
            Ty::Adt(id)
        }
    }

    /// The definition of a struct or enum type, generic arguments
    /// substituted into its fields.
    pub(crate) fn adt_of(&mut self, ty: &Ty) -> Option<AdtDef> {
        match ty {
            Ty::Adt(id) => self.adt(*id).cloned(),
            Ty::Generic(id, _) => {
                self.adt(*id)?;
                self.adt_def_of(ty)
            }
            _ => None,
        }
    }

    /// [`Self::adt_of`] for an already built definition.
    pub(crate) fn adt_def_of(&self, ty: &Ty) -> Option<AdtDef> {
        match ty {
            Ty::Adt(id) => self.adt_def(*id).cloned(),
            Ty::Generic(id, args) => {
                let mut adt = self.adt_def(*id)?.clone();
                for v in &mut adt.variants {
                    for f in &mut v.fields {
                        f.ty = subst(&f.ty, args);
                    }
                }
                Some(adt)
            }
            _ => None,
        }
    }

    /// The `Self` type of a generic impl's item, its parameters taken from
    /// the innermost generic scope.
    pub(crate) fn impl_self_in_scope(&self, impl_def: DefId, template: Ty) -> Ty {
        let params = self.params_of_impl(impl_def);
        if params.is_empty() {
            return template;
        }
        let Some(scope) = self.generic_scopes.last() else {
            return template;
        };
        let args: Option<Vec<Ty>> = params.iter().map(|p| scope.get(&p.name).cloned()).collect();
        match args {
            Some(args) => subst(&template, &args),
            None => template,
        }
    }

    pub(crate) fn params_of_impl(&self, impl_def: DefId) -> Vec<GenericParam> {
        let mut out = Vec::new();
        if let Some(g) = own_generics(&self.krate.def(impl_def).node) {
            params_in(g, &mut out);
        }
        out
    }

    /// A const generic parameter's value as an expression, when `name` is
    /// one in the innermost scope.
    pub(crate) fn const_param_value(&self, name: &str) -> Option<(i128, Ty)> {
        let ty = self.mono.const_tys.last()?.get(name)?.clone();
        match self.generic_param(name)? {
            Ty::ConstArg(n) => Some((n, ty)),
            _ => None,
        }
    }

    /// The array length written as a bare const parameter (`[T; N]`), as
    /// bound in the innermost scope.
    pub(crate) fn generic_len(&self, len: &syn::Expr) -> Option<Ty> {
        let path = match len {
            syn::Expr::Path(p) if p.qself.is_none() => &p.path,
            syn::Expr::Block(b) if b.block.stmts.len() == 1 => match &b.block.stmts[0] {
                syn::Stmt::Expr(syn::Expr::Path(p), None) => &p.path,
                _ => return None,
            },
            _ => return None,
        };
        let name = path.get_ident()?.unraw().to_string();
        self.mono.const_tys.last()?.get(&name)?;
        self.generic_param(&name)
    }

    /// `Name<args>` of a generic struct or enum written in a type.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn generic_adt_ty(
        &mut self,
        id: DefId,
        seg: &syn::PathSegment,
        module: DefId,
        self_ty: Option<&Ty>,
        file: FileId,
        mut vars: Option<&mut Vars>,
        span: Span,
    ) -> Ty {
        let params = self.params_of(id);
        let given: Vec<&syn::GenericArgument> = match &seg.arguments {
            syn::PathArguments::AngleBracketed(a) => a
                .args
                .iter()
                .filter(|g| !matches!(g, syn::GenericArgument::Lifetime(_)))
                .collect(),
            _ => Vec::new(),
        };
        if given.is_empty() {
            if let Some(v) = vars {
                return Ty::Generic(id, params.iter().map(|_| v.general()).collect());
            }
            self.error(
                codes::GENERICS,
                span,
                format!(
                    "missing generic arguments for `{}`",
                    self.krate.def(id).name
                ),
            );
            return Ty::Error;
        }
        if given.len() != params.len() {
            self.error(
                codes::GENERICS,
                span,
                format!(
                    "`{}` takes {} generic argument(s) but {} were supplied",
                    self.krate.def(id).name,
                    params.len(),
                    given.len()
                ),
            );
            return Ty::Error;
        }
        let mut args = Vec::new();
        for (p, g) in params.iter().zip(given) {
            let arg = match (&p.konst, g) {
                (None, syn::GenericArgument::Type(t)) => {
                    self.lower_ty(module, self_ty, t, file, vars.as_deref_mut())
                }
                (Some(kty), g) => {
                    let def = self.krate.def(id);
                    let kty = self.lower_ty(def.module, None, kty, def.file, None);
                    self.const_generic_arg(module, self_ty, g, file, kty, vars.as_deref_mut())
                }
                (None, other) => {
                    self.error(
                        codes::GENERICS,
                        Span::of_node(file, other),
                        format!("`{}` is a type parameter; expected a type", p.name),
                    );
                    Ty::Error
                }
            };
            args.push(arg);
        }
        Ty::Generic(id, args)
    }

    /// A const generic argument: a literal, a block, a constant or a const
    /// parameter in scope.
    pub(crate) fn const_generic_arg(
        &mut self,
        module: DefId,
        self_ty: Option<&Ty>,
        arg: &syn::GenericArgument,
        file: FileId,
        expected: Ty,
        vars: Option<&mut Vars>,
    ) -> Ty {
        let expr: syn::Expr = match arg {
            syn::GenericArgument::Const(e) => e.clone(),
            syn::GenericArgument::Type(syn::Type::Infer(_)) => {
                return match vars {
                    Some(v) => v.general(),
                    None => {
                        self.error(
                            codes::TYPE_ANNOTATIONS_NEEDED,
                            Span::of_node(file, arg),
                            "the placeholder `_` is not allowed in item signatures",
                        );
                        Ty::Error
                    }
                };
            }
            syn::GenericArgument::Type(syn::Type::Path(p)) if p.qself.is_none() => {
                if let Some(name) = p.path.get_ident()
                    && let Some(t) = self.generic_param(&name.to_string())
                {
                    return t;
                }
                syn::Expr::Path(syn::ExprPath {
                    attrs: Vec::new(),
                    qself: None,
                    path: p.path.clone(),
                })
            }
            other => {
                self.error(
                    codes::GENERICS,
                    Span::of_node(file, other),
                    "expected a constant for a const generic parameter",
                );
                return Ty::Error;
            }
        };
        if let Some(t) = self.generic_len(&expr) {
            return t;
        }
        match self.eval_const_expr(module, self_ty, &expr, file, Some(expected)) {
            Some(crate::thir::ConstValue::Int(n)) => Ty::ConstArg(n),
            Some(crate::thir::ConstValue::Bool(b)) => Ty::ConstArg(i128::from(b)),
            Some(crate::thir::ConstValue::Char(c)) => Ty::ConstArg(i128::from(u32::from(c))),
            Some(_) => {
                self.error(
                    codes::GENERICS,
                    Span::of_node(file, arg),
                    "const generic arguments must be integers, `bool` or `char`",
                );
                Ty::Error
            }
            None => Ty::Error,
        }
    }

    /// Readable name of a generic instance, e.g. `Pair<i32, 4>`.
    pub(crate) fn generic_name(&self, id: DefId, args: &[Ty]) -> String {
        if self.closure_struct() == Some(id)
            && let Some(Ty::FnPtr(ps, r)) = args.first()
        {
            let shown: Vec<String> = ps.iter().skip(1).map(|t| self.ty_name(t)).collect();
            return format!("closure({}) -> {}", shown.join(", "), self.ty_name(r));
        }
        let shown: Vec<String> = args.iter().map(|t| self.ty_name(t)).collect();
        format!("{}<{}>", self.krate.path_of(id), shown.join(", "))
    }

    /// Name each generic struct or enum instance as a definition of its own
    /// and drop the templates, so the output has only plain types.
    pub(crate) fn finish_generics(&self, program: &mut Program) {
        let mut names = Instances::default();
        for f in &mut program.fns {
            for t in f.params.iter_mut().chain([&mut f.ret]) {
                names.rename(t);
            }
            if let Some(t) = &mut f.self_ty {
                names.rename(t);
            }
            for l in &mut f.body.locals {
                names.rename(&mut l.ty);
            }
            walk_expr(&mut f.body.value, &mut |n| {
                if let Node::Ty(t) = n {
                    names.rename(t)
                }
            });
        }
        for c in &mut program.consts {
            names.rename(&mut c.ty);
        }
        program.adts.retain(|a| !self.is_generic_adt(a.def));
        for a in &mut program.adts {
            for v in &mut a.variants {
                for fd in &mut v.fields {
                    names.rename(&mut fd.ty);
                }
            }
        }
        // Instance definitions may name further instances in their fields.
        let mut next = 0;
        while next < names.order.len() {
            let (id, args) = names.order[next].clone();
            next += 1;
            let Some(mut adt) = self.adt_def_of(&Ty::Generic(id, args.clone())) else {
                continue;
            };
            adt.def = names.ids[&(id, args.clone())];
            adt.name = self.generic_name(id, &args);
            for v in &mut adt.variants {
                for fd in &mut v.fields {
                    names.rename(&mut fd.ty);
                }
            }
            program.adts.push(adt);
        }
    }
}

/// Output ids of generic struct and enum instances, in first-use order.
#[derive(Default)]
struct Instances {
    ids: HashMap<(DefId, Vec<Ty>), DefId>,
    order: Vec<(DefId, Vec<Ty>)>,
}

impl Instances {
    fn rename(&mut self, ty: &mut Ty) {
        rename_ty(ty, &mut self.ids, &mut self.order);
    }
}

fn rename_ty(
    ty: &mut Ty,
    instances: &mut HashMap<(DefId, Vec<Ty>), DefId>,
    order: &mut Vec<(DefId, Vec<Ty>)>,
) {
    let mut go = |t: &mut Ty| rename_ty(t, instances, order);
    match ty {
        Ty::Generic(id, args) => {
            // Keyed by the arguments as written, so the instance's name and
            // fields come from them.
            let key = (*id, args.clone());
            let n = instances.len() as u32;
            let inst = *instances.entry(key.clone()).or_insert_with(|| {
                order.push(key);
                DefId(INSTANCE_BASE + n)
            });
            *ty = Ty::Adt(inst);
        }
        Ty::Tuple(ts) => ts.iter_mut().for_each(go),
        Ty::Model(m) => m.args.iter_mut().for_each(go),
        Ty::FnPtr(ps, r) => {
            ps.iter_mut().for_each(&mut go);
            go(r);
        }
        Ty::Array(t, _)
        | Ty::Slice(t)
        | Ty::Ref(_, t)
        | Ty::Option(t)
        | Ty::Vec(t)
        | Ty::Cow(t)
        | Ty::Signal(t)
        | Ty::ModelList(t, _)
        | Ty::ModelSet(t, _)
        | Ty::Range(t, _) => go(t),
        Ty::Result(a, b) | Ty::ModelMap(a, b, _) => {
            go(a);
            go(b);
        }
        _ => {}
    }
}

/// A node [`walk_expr`] visits.
pub(crate) enum Node<'a> {
    Ty(&'a mut Ty),
    Local(&'a mut LocalId),
}

/// Renumber the locals of `e` by `by`, for an expression moved into a body
/// whose locals it is appended to.
pub(crate) fn shift_locals(e: &mut Expr, by: u32) {
    walk_expr(e, &mut |n| {
        if let Node::Local(l) = n {
            l.0 += by;
        }
    });
}

fn walk_pat(p: &mut Pat, f: &mut impl FnMut(Node<'_>)) {
    f(Node::Ty(&mut p.ty));
    match &mut p.kind {
        PatKind::Binding { local, sub, .. } => {
            f(Node::Local(local));
            if let Some(s) = sub {
                walk_pat(s, f);
            }
        }
        PatKind::Tuple(ps) | PatKind::Or(ps) => ps.iter_mut().for_each(|q| walk_pat(q, f)),
        PatKind::Adt { fields, .. } => fields.iter_mut().for_each(|(_, q)| walk_pat(q, f)),
        PatKind::LangVariant { value: Some(v), .. } | PatKind::Deref(v) => walk_pat(v, f),
        PatKind::Slice {
            prefix,
            rest,
            suffix,
        } => {
            prefix.iter_mut().for_each(|q| walk_pat(q, f));
            suffix.iter_mut().for_each(|q| walk_pat(q, f));
            if let Some(r) = rest {
                walk_pat(r, f);
            }
        }
        _ => {}
    }
}

fn walk_block(b: &mut Block, f: &mut impl FnMut(Node<'_>)) {
    for s in &mut b.stmts {
        match s {
            Stmt::Let {
                pat,
                init,
                otherwise,
                ..
            } => {
                walk_pat(pat, f);
                if let Some(e) = init {
                    walk_expr(e, f);
                }
                if let Some(e) = otherwise {
                    walk_expr(e, f);
                }
            }
            Stmt::Expr(e) => walk_expr(e, f),
        }
    }
    if let Some(t) = &mut b.tail {
        walk_expr(t, f);
    }
}

/// Visit every type and local in an expression tree.
fn walk_expr(e: &mut Expr, f: &mut impl FnMut(Node<'_>)) {
    f(Node::Ty(&mut e.ty));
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
        | ExprKind::Loop { body: a, .. } => walk_expr(a, f),
        ExprKind::Binary(_, a, b)
        | ExprKind::Logic(_, a, b)
        | ExprKind::Assign(a, b)
        | ExprKind::AssignOp(_, a, b)
        | ExprKind::Index(a, b)
        | ExprKind::VecRepeat(a, b) => {
            walk_expr(a, f);
            walk_expr(b, f);
        }
        ExprKind::Call { callee, args } => {
            if let Callee::Indirect(c) = callee {
                walk_expr(c, f);
            }
            args.iter_mut().for_each(|a| walk_expr(a, f));
        }
        ExprKind::SubSlice {
            base, start, end, ..
        } => {
            walk_expr(base, f);
            for x in [start, end].into_iter().flatten() {
                walk_expr(x, f);
            }
        }
        ExprKind::Adt { ty, fields, .. } => {
            f(Node::Ty(ty));
            fields.iter_mut().for_each(|a| walk_expr(a, f));
        }
        ExprKind::LangVariant { value, .. } => {
            if let Some(v) = value {
                walk_expr(v, f);
            }
        }
        ExprKind::Tuple(xs)
        | ExprKind::Command { args: xs, .. }
        | ExprKind::Array(xs)
        | ExprKind::VecLit(xs) => {
            xs.iter_mut().for_each(|a| walk_expr(a, f));
        }
        ExprKind::Block(b) => walk_block(b, f),
        ExprKind::If {
            cond,
            then,
            otherwise,
        } => {
            walk_expr(cond, f);
            walk_expr(then, f);
            if let Some(o) = otherwise {
                walk_expr(o, f);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            walk_expr(scrutinee, f);
            for Arm { pat, guard, body } in arms {
                walk_pat(pat, f);
                if let Some(g) = guard {
                    walk_expr(g, f);
                }
                walk_expr(body, f);
            }
        }
        ExprKind::Break { value, .. } | ExprKind::Return(value) | ExprKind::Trap(_, value) => {
            if let Some(v) = value {
                walk_expr(v, f);
            }
        }
        ExprKind::Local(l)
        | ExprKind::ComponentRow { entity: l, .. }
        | ExprKind::HasComponent { entity: l, .. } => f(Node::Local(l)),
        ExprKind::Query { entity, body, .. } => {
            f(Node::Local(entity));
            walk_expr(body, f);
        }
        ExprKind::Ui(tree) => {
            for e in tree.exprs_mut() {
                walk_expr(e, f);
            }
        }
        ExprKind::Lit(_)
        | ExprKind::Const(_)
        | ExprKind::Static(_)
        | ExprKind::FnPtr(_)
        | ExprKind::Continue(_)
        | ExprKind::ModuleEvent(_)
        | ExprKind::ModelHandle(_)
        | ExprKind::ResourceRow { .. }
        | ExprKind::Error => {}
    }
}

impl FnCx<'_, '_> {
    /// The type of a struct or enum named in an expression or pattern: a
    /// generic one gets fresh variables for its arguments.
    pub(crate) fn adt_ty(&mut self, id: DefId) -> Ty {
        if self.cx.is_generic_adt(id) {
            let n = self.cx.params_of(id).len();
            Ty::Generic(id, (0..n).map(|_| self.vars.general()).collect())
        } else {
            Ty::Adt(id)
        }
    }

    /// Generic arguments of a call to `item`: explicit ones from a
    /// turbofish (the item's own parameters, after those of its impl), or
    /// fresh variables; `None` after reporting a count mismatch.
    pub(crate) fn call_generics(
        &mut self,
        item: DefId,
        turbofish: Option<Vec<Ty>>,
        span: Span,
    ) -> Option<Vec<Ty>> {
        let all = self.cx.params_of(item).len();
        let own = {
            let mut v = Vec::new();
            if let Some(g) = own_generics(&self.cx.def(item).node) {
                params_in(g, &mut v);
            }
            v.len()
        };
        match turbofish {
            Some(given) if own > 0 => {
                if given.len() != own {
                    self.error(
                        codes::GENERICS,
                        span,
                        format!(
                            "`{}` takes {own} generic argument(s) but {} were supplied",
                            self.cx.def(item).name,
                            given.len()
                        ),
                    );
                    return None;
                }
                let mut args: Vec<Ty> = (own..all).map(|_| self.vars.general()).collect();
                args.extend(given);
                Some(args)
            }
            _ => Some((0..all).map(|_| self.vars.general()).collect()),
        }
    }

    /// Tie the parameters of a generic impl to the `Self` type a call names
    /// (`Pair::<i32>::new(..)`, `Pair::new(..)`).
    pub(crate) fn bind_impl_args(&mut self, item: DefId, self_ty: Option<&Ty>, args: &[Ty]) {
        let Some(st) = self_ty else { return };
        let Some(parent) = self.cx.def(item).parent else {
            return;
        };
        if self.cx.def(parent).kind == DefKind::Trait {
            // A trait's own item: its parameters are the trait's arguments
            // for `Self`, when the bound or the only impl gives them.
            let st = self.shallow(st);
            let n = self.cx.params_of(parent).len().min(args.len());
            if n > 0
                && let Some(targs) = self.cx.trait_args_of(&st, parent)
            {
                for (a, t) in args[..n].iter().zip(targs) {
                    self.vars.unify(a, &t);
                }
            }
            return;
        }
        if self.cx.def(parent).kind != DefKind::Impl || self.cx.params_of_impl(parent).is_empty() {
            return;
        }
        let Some(template) = self.cx.impl_self_ty(parent) else {
            return;
        };
        let n = self.cx.params_of_impl(parent).len();
        let bound = subst(&template, &args[..n.min(args.len())]);
        self.vars.unify(&bound, st);
    }

    /// The instance of a method of `self_ty` named without a call (operator
    /// impls, `Type::method` values): one of a generic impl, or on a type
    /// not yet inferred, is named once the body is inferred.
    pub(crate) fn method_instance(&mut self, item: DefId, self_ty: Ty) -> FnId {
        let n = self.cx.params_of(item).len();
        if n == 0 && !self_ty.contains_infer() {
            return self.cx.instance(item, Some(self_ty));
        }
        let args: Vec<Ty> = (0..n).map(|_| self.vars.general()).collect();
        self.bind_impl_args(item, Some(&self_ty), &args);
        self.pending_instance(item, Some(self_ty), args)
    }

    /// A const generic parameter used as a value.
    pub(crate) fn const_param_expr(&mut self, name: &str, span: Span) -> Option<Expr> {
        let (n, ty) = self.cx.const_param_value(name)?;
        let lit = match ty {
            Ty::Bool => Lit::Bool(n != 0),
            Ty::Char => Lit::Char(char::from_u32(n as u32).unwrap_or('\0')),
            _ => Lit::Int(n),
        };
        Some(mk(ExprKind::Lit(lit), ty, span))
    }

    /// A generic argument written in a turbofish.
    pub(crate) fn turbofish_arg(&mut self, arg: &syn::GenericArgument) -> Option<Ty> {
        match arg {
            syn::GenericArgument::Type(t) => Some(self.lower_ty(t)),
            syn::GenericArgument::Const(_) => {
                let (module, file, self_ty) = (self.module, self.file, self.self_ty.clone());
                Some(self.cx.const_generic_arg(
                    module,
                    self_ty.as_ref(),
                    arg,
                    file,
                    Ty::usize(),
                    Some(&mut self.vars),
                ))
            }
            _ => None,
        }
    }
}
