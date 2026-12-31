//! Method calls: receiver auto-deref / auto-ref and static dispatch.

use mirui_schema::api::{CallableRef, Receiver, TyRef};
use syn::ext::IdentExt;

use super::RecvKind;
use super::expr::{FnCx, err_expr, mk};
use crate::diag::{Diagnostic, Span, codes};
use crate::hir::DefId;
use crate::thir::*;

impl FnCx<'_, '_> {
    pub fn method_call(&mut self, m: &syn::ExprMethodCall, expected: Option<&Ty>) -> Expr {
        let span = self.span(m);
        if let Some(e) = self.try_iterator_chain(m, expected) {
            return e;
        }
        if let Some(e) = self.component_read_test(m) {
            return e;
        }
        if let Some(e) = self.query_get_value(m) {
            return e;
        }
        if let Some(e) = self.command_call(m) {
            return e;
        }
        if let Some(e) = self.scope_call(m) {
            return e;
        }
        let name = m.method.unraw().to_string();
        let args: Vec<&syn::Expr> = m.args.iter().collect();
        // `s[a..b].len()`: the method auto-borrows the sub-slice, mutably
        // for a method taking `&mut self`.
        let recv = match m.receiver.as_ref() {
            syn::Expr::Index(ix) if matches!(ix.index.as_ref(), syn::Expr::Range(_)) => {
                let syn::Expr::Range(range) = ix.index.as_ref() else {
                    unreachable!()
                };
                let rspan = self.span(ix);
                let mutable = MUT_SLICE_METHODS.contains(&name.as_str());
                self.sub_slice(&ix.expr, range, mutable, rspan)
            }
            r => self.expr(r, None),
        };
        let turbofish = m.turbofish.as_ref().map(|t| {
            t.args
                .iter()
                .filter_map(|a| match a {
                    syn::GenericArgument::Type(t) => Some(self.lower_ty(t)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        });
        let outer = std::mem::replace(
            &mut self.update_receiver,
            match m.receiver.as_ref() {
                syn::Expr::Path(p) if name == "update" => p.path.get_ident().map(|i| i.to_string()),
                _ => None,
            },
        );
        let e = self.method_on(recv, &name, &args, turbofish, expected, span);
        self.update_receiver = outer;
        e
    }

    pub fn method_on(
        &mut self,
        recv: Expr,
        name: &str,
        args: &[&syn::Expr],
        turbofish: Option<Vec<Ty>>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        let mut cur = recv;
        for _ in 0..8 {
            let t = self.shallow(&cur.ty);
            match &t {
                Ty::Error => {
                    self.discard_args(args.iter().copied());
                    return err_expr(span);
                }
                Ty::Infer(_) => {
                    // For integer `min`/`max`/`clamp`, infer the concrete
                    // integer type from `expected` or the arguments before
                    // falling back to `i32` (matches rustc).
                    if self.vars.is_int_var(&t)
                        && ((matches!(name, "min" | "max") && args.len() == 1)
                            || (name == "clamp" && args.len() == 2))
                    {
                        if let Some(e) = expected.map(|e| self.shallow(e))
                            && matches!(e, Ty::Int(_))
                        {
                            self.vars.unify(&t, &e);
                        }
                        let lowered_args: Vec<Expr> =
                            args.iter().map(|a| self.expr(a, Some(&t))).collect();
                        for a in &lowered_args {
                            let at = self.shallow(&a.ty);
                            if matches!(at, Ty::Int(_)) {
                                self.vars.unify(&t, &at);
                            }
                        }
                        if self.vars.is_int_var(&self.shallow(&t)) {
                            self.vars.unify(&t, &Ty::Int(IntTy::I32));
                        }
                        let ty = self.shallow(&t);
                        if matches!(ty, Ty::Int(_)) {
                            let cur = self.coerce(cur, &ty);
                            let lowered_args: Vec<Expr> = lowered_args
                                .into_iter()
                                .map(|a| self.coerce(a, &ty))
                                .collect();
                            let v0 = self.fresh_ident("a");
                            let v1 = self.fresh_ident("b");
                            let (bindings, body): (Vec<_>, syn::Expr) = match name {
                                "min" => (
                                    vec![
                                        (v0.clone(), cur, false),
                                        (v1.clone(), lowered_args[0].clone(), false),
                                    ],
                                    syn::parse_quote!(if #v0 < #v1 { #v0 } else { #v1 }),
                                ),
                                "max" => (
                                    vec![
                                        (v0.clone(), cur, false),
                                        (v1.clone(), lowered_args[0].clone(), false),
                                    ],
                                    syn::parse_quote!(if #v0 > #v1 { #v0 } else { #v1 }),
                                ),
                                _ => {
                                    let v2 = self.fresh_ident("c");
                                    (
                                        vec![
                                            (v0.clone(), cur, false),
                                            (v1.clone(), lowered_args[0].clone(), false),
                                            (v2.clone(), lowered_args[1].clone(), false),
                                        ],
                                        syn::parse_quote!(if #v1 > #v2 {
                                            panic!("min > max")
                                        } else if #v0 < #v1 {
                                            #v1
                                        } else if #v0 > #v2 {
                                            #v2
                                        } else {
                                            #v0
                                        }),
                                    )
                                }
                            };
                            return self.with_bindings(bindings, &body, Some(&ty), span);
                        }
                    }
                    // Trait methods (`Ord`, `PartialOrd`, `PartialEq`,
                    // `Clone`, `ToString`) do not need the type: the literal
                    // falls back to `i32` / `f64` as in rustc. Inherent ones
                    // (`abs`, `pow`, float `max`) do.
                    const TRAIT: &[&str] = &[
                        "cmp",
                        "partial_cmp",
                        "eq",
                        "ne",
                        "lt",
                        "le",
                        "gt",
                        "ge",
                        "clone",
                        "to_string",
                    ];
                    let fallback = if self.vars.is_int_var(&t)
                        && (TRAIT.contains(&name)
                            || matches!(name, "min" | "max" | "clamp")
                            || (args.is_empty() && matches!(name, "px" | "pct" | "em")))
                    {
                        Some(Ty::Int(IntTy::I32))
                    } else if self.vars.is_float_var(&t)
                        && args.is_empty()
                        && matches!(name, "px" | "pct" | "em")
                    {
                        Some(Ty::Float(FloatTy::F32))
                    } else if self.vars.is_float_var(&t) && TRAIT.contains(&name) {
                        Some(Ty::Float(FloatTy::F64))
                    } else {
                        None
                    };
                    let fallback = fallback.or_else(|| {
                        (name == "into" && args.is_empty())
                            .then(|| self.literal_type_for_into(&t, expected))
                            .flatten()
                    });
                    if let Some(f) = fallback
                        && self.vars.unify(&t, &f)
                    {
                        continue;
                    }
                    if self.vars.is_numeric(&t) {
                        self.error(
                            codes::AMBIGUOUS_NUMERIC,
                            span,
                            format!(
                                "can't call method `{name}` on ambiguous numeric type `{}`",
                                self.show(&t)
                            ),
                        );
                    } else if !self.tainted() {
                        self.error(
                            codes::TYPE_ANNOTATIONS_NEEDED,
                            span,
                            format!("type annotations needed before calling `{name}`"),
                        );
                    }
                    return err_expr(span);
                }
                _ => {}
            }
            // `DimensionExt` postfix helpers (`16.px()`, `50.pct()`, `1.em()`, `0.5.em()`, `w.px()`).
            if args.is_empty() && matches!(name, "px" | "pct" | "em") {
                let body: Option<syn::Expr> = match &t {
                    Ty::Int(IntTy::I32) => {
                        let v = self.fresh_ident("dim");
                        let expr = match name {
                            "px" => syn::parse_quote!(::mirui::types::Dimension::px(#v)),
                            "pct" => syn::parse_quote!(::mirui::types::Dimension::percent(#v)),
                            _ => syn::parse_quote!(::mirui::types::Dimension::em(#v)),
                        };
                        return self.with_bindings(vec![(v, cur, false)], &expr, expected, span);
                    }
                    Ty::Float(FloatTy::F32) => {
                        let v = self.fresh_ident("dim");
                        let expr = match name {
                            "px" => {
                                syn::parse_quote!(::mirui::types::Dimension::Px(::mirui::types::Fixed::from_f32(#v)))
                            }
                            "pct" => {
                                syn::parse_quote!(::mirui::types::Dimension::Percent(::mirui::types::Fixed::from_f32(#v)))
                            }
                            _ => {
                                syn::parse_quote!(::mirui::types::Dimension::Em(::mirui::types::Fixed::from_f32(#v)))
                            }
                        };
                        return self.with_bindings(vec![(v, cur, false)], &expr, expected, span);
                    }
                    Ty::Extern(x) if x.desc.name == "Fixed" => {
                        let v = self.fresh_ident("dim");
                        let expr = match name {
                            "px" => syn::parse_quote!(::mirui::types::Dimension::Px(#v)),
                            "pct" => syn::parse_quote!(::mirui::types::Dimension::Percent(#v)),
                            _ => syn::parse_quote!(::mirui::types::Dimension::Em(#v)),
                        };
                        return self.with_bindings(vec![(v, cur, false)], &expr, expected, span);
                    }
                    _ => None,
                };
                let _ = body;
            }
            // `clone` / `to_owned` on Copy values (and ranges of them) copy
            // them.
            let copied = |cx: &Self, t: &Ty| match t {
                Ty::Range(e, _) => cx.cx.is_copy(&cx.shallow(e)),
                t => cx.cx.is_copy(t),
            };
            if matches!(name, "clone" | "to_owned") && args.is_empty() {
                // `handle.clone()` on a `model!(M)` handle returns another
                // handle (`&M`), even when `M` derives `Clone` or `Copy`.
                // Inside `impl M`, `&self` is the receiver itself, not a handle.
                if name == "clone"
                    && let Ty::Ref(false, inner) = &t
                    && let inner = self.shallow(inner)
                    && self.cx.is_model_ty(&inner)
                    && !matches!(
                        &cur.kind,
                        ExprKind::Local(l)
                            if self.locals[l.0 as usize].name == "self"
                                && self.self_ty.as_ref() == Some(&inner)
                    )
                {
                    return cur;
                }
                // A range is rebuilt from its bounds; moving it would leave
                // the place empty.
                let range = match &t {
                    Ty::Ref(_, inner) => self.shallow(inner),
                    t => t.clone(),
                };
                if let Ty::Range(_, inclusive) = &range
                    && copied(self, &range)
                {
                    let r = if matches!(t, Ty::Ref(..)) {
                        cur
                    } else {
                        self.autoref(cur, false)
                    };
                    let a = self.fresh_ident("range");
                    self.scopes.push(Vec::new());
                    let (bind, _) = self.temp_stmt(&a, r, false);
                    let rebuilt: syn::Expr = if *inclusive {
                        syn::parse_quote!((*#a).__lo..=(*#a).__hi)
                    } else {
                        syn::parse_quote!((*#a).__lo..(*#a).__hi)
                    };
                    let value = self.expr(&rebuilt, Some(&range));
                    self.scopes.pop();
                    let ty = value.ty.clone();
                    return mk(
                        ExprKind::Block(Block {
                            stmts: vec![bind],
                            tail: Some(Box::new(value)),
                        }),
                        ty,
                        span,
                    );
                }
                match &t {
                    Ty::Ref(false, inner) if copied(self, &self.shallow(inner)) => {
                        let inner = self.shallow(inner);
                        return mk(ExprKind::Deref(Box::new(cur)), inner, span);
                    }
                    other
                        if !matches!(other, Ty::Ref(..))
                            && copied(self, other)
                            && !matches!(other, Ty::Adt(_) | Ty::Generic(..)) =>
                    {
                        return cur;
                    }
                    Ty::Adt(_) | Ty::Generic(..)
                        if self.cx.is_copy(&t) && self.cx.trait_item(&t, "clone").is_none() =>
                    {
                        return cur;
                    }
                    _ => {}
                }
            }
            if let Ty::Model(m) = t {
                return self.model_method(cur, m, name, args, span);
            }
            if let Ty::ModelList(item, handle) = t {
                return self.model_list_method(cur, *item, handle, name, args, expected, span);
            }
            if let Ty::ModelMap(key, item, handle) = t {
                return self.model_map_method(cur, *key, *item, handle, name, args, expected, span);
            }
            if let Ty::ModelSet(key, handle) = t {
                return self.model_set_method(cur, *key, handle, name, args, expected, span);
            }
            // Lower primitive wrapping arithmetic directly to binary/unary ops
            // (VM integer ops wrap with release-mode two's-complement semantics),
            // avoiding per-operation prelude function call overhead.
            if let Ty::Int(ity) = t
                && turbofish.is_none()
            {
                let bin = match name {
                    "wrapping_add" if args.len() == 1 => Some(BinOp::Add),
                    "wrapping_sub" if args.len() == 1 => Some(BinOp::Sub),
                    "wrapping_mul" if args.len() == 1 => Some(BinOp::Mul),
                    _ => None,
                };
                if let Some(op) = bin {
                    let rhs = self.expr(args[0], Some(&t));
                    let rhs = self.coerce(rhs, &t);
                    return mk(ExprKind::Binary(op, Box::new(cur), Box::new(rhs)), t, span);
                }
                if name == "wrapping_neg" && args.is_empty() {
                    if ity.signed() {
                        return mk(ExprKind::Unary(UnOp::Neg, Box::new(cur)), t, span);
                    }
                    let zero = mk(ExprKind::Lit(Lit::Int(0)), t.clone(), span);
                    return mk(
                        ExprKind::Binary(BinOp::Sub, Box::new(zero), Box::new(cur)),
                        t,
                        span,
                    );
                }
            }
            if let Some(e) = self.lang_method(
                cur.clone(),
                &t,
                name,
                args,
                turbofish.as_deref(),
                expected,
                span,
            ) {
                return e;
            }
            // `x.into()` from one number type to another.
            if name == "into"
                && args.is_empty()
                && matches!(t, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char)
                && let Some(to) = expected.map(|e| self.shallow(e))
                && matches!(to, Ty::Int(_) | Ty::Float(_))
                && to != t
            {
                return self.numeric_into(cur, &to, span);
            }
            // `x.into()` through `From` of the expected type.
            if name == "into"
                && args.is_empty()
                && let Some(e) = self.convert_via_from(&cur, &t, expected, span)
            {
                return e;
            }
            // `ToString` through a module type's `Display` impl.
            if name == "to_string"
                && args.is_empty()
                && matches!(t, Ty::Adt(_))
                && self.cx.implements(&t, "Display")
                && self.cx.inherent_item(&t, name).is_none()
            {
                let v = self.fresh_ident("shown");
                let body: syn::Expr = syn::parse_quote!(format!("{}", #v));
                return self.with_bindings(vec![(v, cur, false)], &body, expected, span);
            }
            // A target the rest of the body fixes: converted once it is
            // known (see `settle_into`).
            if name == "into"
                && args.is_empty()
                && !matches!(t, Ty::Ref(..) | Ty::Infer(_))
                && let Some(to) = expected.map(|e| self.shallow(e))
                && matches!(to, Ty::Infer(_))
                && !self.vars.is_int_var(&to)
                && !self.vars.is_float_var(&to)
            {
                self.pending_intos.push(t.clone());
                let name = format!("__into#{}", self.pending_intos.len() - 1);
                return mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic(name),
                        args: vec![cur],
                    },
                    to,
                    span,
                );
            }
            // `From<[M; N]>` / `From<Vec<M>>` for `ModelList<M>` via `.into()`.
            if name == "into"
                && args.is_empty()
                && let Some(to) = expected.map(|e| self.shallow(e))
                && let Ty::ModelList(elem, false) = to
            {
                match &t {
                    Ty::Array(a, _) => {
                        self.vars.unify(a, &elem);
                        let vec_ty = Ty::Vec(elem.clone());
                        let vec_expr = match cur.kind {
                            ExprKind::Array(items) => mk(ExprKind::VecLit(items), vec_ty, span),
                            _ => mk(
                                ExprKind::Call {
                                    callee: Callee::Intrinsic("Vec::from_array".into()),
                                    args: vec![cur],
                                },
                                vec_ty,
                                span,
                            ),
                        };
                        return mk(
                            ExprKind::Call {
                                callee: Callee::Intrinsic("ModelList::staged_from_vec".into()),
                                args: vec![vec_expr],
                            },
                            Ty::ModelList(elem, false),
                            span,
                        );
                    }
                    Ty::Vec(a) => {
                        self.vars.unify(a, &elem);
                        return mk(
                            ExprKind::Call {
                                callee: Callee::Intrinsic("ModelList::staged_from_vec".into()),
                                args: vec![cur],
                            },
                            Ty::ModelList(elem, false),
                            span,
                        );
                    }
                    _ => {}
                }
            }
            // `From<Vec<T>>` / `From<&'static [T]>` for `Cow<'static, [T]>` via `.into()`.
            if name == "into"
                && args.is_empty()
                && let Some(to) = expected.map(|e| self.shallow(e))
                && let Ty::Cow(elem) = to
            {
                match &t {
                    Ty::Vec(a) => {
                        self.vars.unify(a, &elem);
                        return mk(
                            ExprKind::LangVariant {
                                variant: 1,
                                value: Some(Box::new(cur)),
                            },
                            Ty::Cow(elem),
                            span,
                        );
                    }
                    Ty::Ref(false, inner) => {
                        let inner = self.shallow(inner);
                        if let Ty::Slice(a) | Ty::Array(a, _) = inner {
                            self.vars.unify(&a, &elem);
                            let slice_ty = Ty::Ref(false, Box::new(Ty::Slice(elem.clone())));
                            let v = self.coerce(cur, &slice_ty);
                            return mk(
                                ExprKind::LangVariant {
                                    variant: 0,
                                    value: Some(Box::new(v)),
                                },
                                Ty::Cow(elem),
                                span,
                            );
                        }
                    }
                    _ => {}
                }
            }
            // `&[T]::try_into` -> `Result<[T; N], ()>`.
            if name == "try_into"
                && args.is_empty()
                && let Ty::Ref(false, inner) = &t
                && let inner_ty = self.shallow(inner)
                && let Ty::Slice(elem) | Ty::Array(elem, _) = &inner_ty
            {
                let slice_ty = Ty::Ref(false, Box::new(Ty::Slice(elem.clone())));
                let slice_val = self.coerce(cur, &slice_ty);
                let ok_ty = match expected.map(|e| self.shallow(e)) {
                    Some(Ty::Result(ok, _)) => *ok,
                    _ => self.vars.general(),
                };
                return mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("slice::try_into_array".into()),
                        args: vec![slice_val],
                    },
                    Ty::Result(Box::new(ok_ty), Box::new(Ty::Unit)),
                    span,
                );
            }
            // `From<T> for T`: `x.into()` where the target is `x`'s own type.
            if name == "into"
                && args.is_empty()
                && !matches!(t, Ty::Ref(..))
                && expected.is_none_or(|e| {
                    let e = self.shallow(e);
                    e == t || matches!(e, Ty::Infer(_)) && self.vars.unify(&e, &t)
                })
            {
                return cur;
            }
            // Inherent methods declared on a generated `*Handle` alias
            // (`impl ModelHandle { ... }`, which lowers to `impl &Model`).
            if let Ty::Ref(false, inner) = &t
                && self.cx.is_model_ty(&self.shallow(inner))
                && let Some(item) = self.cx.inherent_item(&t, name)
                && self.cx.def(item).kind == crate::hir::DefKind::Fn
            {
                return self.finish_method(cur, item, t.clone(), args, turbofish, span);
            }
            if !matches!(t, Ty::Ref(..)) {
                let found = self
                    .cx
                    .inherent_item(&t, name)
                    .or_else(|| self.cx.trait_item(&t, name).map(|(i, _)| i));
                if let Some(item) = found
                    && self.cx.def(item).kind == crate::hir::DefKind::Fn
                {
                    return self.finish_method(cur, item, t.clone(), args, turbofish, span);
                }
                // A model handle or owned child reads a field through its
                // getter; an owned child's getter gives the child's handle.
                if let Ty::Adt(id) = &t
                    && args.is_empty()
                    && let Some(adt) = self.cx.adt(*id).filter(|a| a.is_model).cloned()
                    && let Some(i) = adt.variants[0].fields.iter().position(|f| f.name == name)
                {
                    let ty = adt.variants[0].fields[i].ty.clone();
                    if let Ty::ModelList(item, _) = ty {
                        return mk(
                            ExprKind::Field(Box::new(cur), i as u32),
                            Ty::ModelList(item, true),
                            span,
                        );
                    }
                    if let Ty::ModelMap(key, item, _) = ty {
                        return mk(
                            ExprKind::Field(Box::new(cur), i as u32),
                            Ty::ModelMap(key, item, true),
                            span,
                        );
                    }
                    if let Ty::ModelSet(key, _) = ty {
                        return mk(
                            ExprKind::Field(Box::new(cur), i as u32),
                            Ty::ModelSet(key, true),
                            span,
                        );
                    }
                    let field = mk(ExprKind::Field(Box::new(cur), i as u32), ty.clone(), span);
                    if self.cx.is_model_ty(&ty) {
                        return mk(
                            ExprKind::Ref(false, Box::new(field)),
                            Ty::Ref(false, Box::new(ty)),
                            span,
                        );
                    }
                    return field;
                }
                // `handle.clone()`: another handle to the same model.
                if name == "clone"
                    && args.is_empty()
                    && self.cx.is_model_ty(&t)
                    && matches!(cur.kind, ExprKind::Deref(_))
                {
                    return mk(
                        ExprKind::Ref(false, Box::new(cur)),
                        Ty::Ref(false, Box::new(t.clone())),
                        span,
                    );
                }
                // `{watch}_revision()`: a `u64` held after the declared fields.
                if let Ty::Adt(id) = &t
                    && args.is_empty()
                    && let Some(adt) = self.cx.adt(*id).filter(|a| a.is_model)
                    && let Some(k) = name
                        .strip_suffix("_revision")
                        .and_then(|w| adt.watches.iter().position(|n| n == w))
                {
                    let i = adt.variants[0].fields.len() + k;
                    return mk(
                        ExprKind::Field(Box::new(cur), i as u32),
                        Ty::Int(IntTy::U64),
                        span,
                    );
                }
                // `model.read(|m| ...)` and `model.update(|m| ...)` on a
                // module `#[model]` handle or owned child model.
                if let Ty::Adt(id) = &t
                    && matches!(name, "read" | "update")
                    && args.len() == 1
                    && self.cx.adt(*id).is_some_and(|a| a.is_model)
                {
                    if name == "update" {
                        let r = self.reborrow(cur, true);
                        return self.lift_model_update(*id, r, args[0], expected, span);
                    }
                    let r = self.reborrow(cur, false);
                    let tmp = self.fresh_ident("model");
                    let sp = proc_macro2::Span::call_site();
                    return match super::builtin::inline_call(args[0], &[quote::quote!(#tmp)], sp) {
                        Ok(body) => {
                            self.with_bindings(vec![(tmp, r, false)], &body, expected, span)
                        }
                        Err(msg) => self.closure_arg_error(span, msg),
                    };
                }
                if let Ty::Extern(x) = &t
                    && let Some(entry) = self.cx.extern_method(x, name)
                {
                    return self.native_call(
                        entry.namespace,
                        entry.id.unwrap_or(0),
                        entry.item,
                        Some(cur),
                        args,
                        span,
                    );
                }
                if let Ty::Extern(x) = &t
                    && name == "update"
                    && x.desc.name == "Signal"
                    && let [f] = args
                    && self.cx.extern_method(x, "get_untracked").is_some()
                {
                    return self.signal_update(cur, f, span);
                }
                if let Ty::Signal(elem) = &t {
                    match (name, args) {
                        ("get" | "get_untracked", []) => {
                            let r = self.autoref(cur, false);
                            let intrinsic = if name == "get" {
                                "Signal::get_any"
                            } else {
                                "Signal::get_untracked_any"
                            };
                            return mk(
                                ExprKind::Call {
                                    callee: Callee::Intrinsic(intrinsic.into()),
                                    args: vec![r],
                                },
                                (**elem).clone(),
                                span,
                            );
                        }
                        ("set", [val]) => {
                            let r = self.autoref(cur, false);
                            let v = self.expr_coerce(val, elem);
                            return mk(
                                ExprKind::Call {
                                    callee: Callee::Intrinsic("Signal::set_any".into()),
                                    args: vec![r, v],
                                },
                                Ty::Unit,
                                span,
                            );
                        }
                        ("clone", []) => {
                            let r = self.autoref(cur, false);
                            return mk(
                                ExprKind::Call {
                                    callee: Callee::Intrinsic("Signal::clone_any".into()),
                                    args: vec![r],
                                },
                                t.clone(),
                                span,
                            );
                        }
                        ("update", [f]) => {
                            return self.signal_update(cur, f, span);
                        }
                        ("with", [f]) => {
                            return self.signal_with(cur, f, expected, span);
                        }
                        _ => {}
                    }
                }
            }
            // Auto-deref.
            match t {
                Ty::Ref(_, inner) => {
                    let s = cur.span;
                    cur = mk(ExprKind::Deref(Box::new(cur)), *inner, s);
                }
                Ty::String => {
                    let s = cur.span;
                    let r = self.autoref(cur, false);
                    let as_str = mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("String::as_str".into()),
                            args: vec![r],
                        },
                        Ty::Ref(false, Box::new(Ty::Str)),
                        s,
                    );
                    cur = mk(ExprKind::Deref(Box::new(as_str)), Ty::Str, s);
                }
                other => {
                    let shown = self.show(&other);
                    self.discard_args(args.iter().copied());
                    let mut d = Diagnostic::error(
                        codes::NO_METHOD,
                        span,
                        format!("no method named `{name}` found for `{shown}`"),
                    );
                    if let Ty::Extern(x) = &other {
                        d = d.note(format!(
                            "`{}::{}` has no method `{name}` in the API catalog",
                            x.namespace, x.desc.name
                        ));
                        if x.desc.name == "StyleSheet" && name == "bind_class" {
                            // Its rule is a native closure the module cannot
                            // hand over.
                            d = d.help(
                                "build the class from a style preset with `class` or `set`, \
                                 and give a widget a style that changes with `${ .. }` in its \
                                 `ui!` tree",
                            );
                        }
                        if let Some(help) = crate::undescribed::help(x.namespace, x.desc.name, name)
                        {
                            d = d.help(help);
                        }
                    }
                    self.push_diag(d);
                    return err_expr(span);
                }
            }
        }
        err_expr(span)
    }

    /// A method of a framework model: on a prepared local its prepared
    /// methods and `into()`, which installs it as a model; on a handle the
    /// model's methods and field getters.
    fn model_method(
        &mut self,
        recv: Expr,
        m: ModelTy,
        name: &str,
        args: &[&syn::Expr],
        span: Span,
    ) -> Expr {
        let model = m.desc.name;
        let found = self
            .cx
            .catalog
            .find_callable(m.namespace, &mut |c| match c {
                CallableRef::ModelPrepared { model: d, item } => {
                    m.prepared && d.name == model && item.name == name
                }
                CallableRef::ModelAdopt(d) => m.prepared && d.name == model && name == "into",
                CallableRef::ModelMethod { model: d, item } => {
                    !m.prepared && d.name == model && item.name == name
                }
                CallableRef::ModelGet { model: d, field } => {
                    !m.prepared && d.name == model && field.name == name
                }
                _ => false,
            });
        let Some(entry) = found else {
            self.discard_args(args.iter().copied());
            self.error(
                codes::NO_METHOD,
                span,
                format!("no method named `{name}` found for `{}`", Ty::Model(m)),
            );
            return err_expr(span);
        };
        let (namespace, id) = (entry.namespace, entry.id.unwrap_or(0));
        let ret = match entry.item {
            CallableRef::ModelAdopt(_) => Ty::Model(ModelTy {
                prepared: false,
                ..m
            }),
            CallableRef::ModelGet { field, .. } => {
                let prev = std::mem::replace(&mut self.cx.erased_args, m.args);
                let ty = self.cx.ty_from_ref(&field.ty, span);
                self.cx.erased_args = prev;
                ty
            }
            item => {
                if let CallableRef::ModelMethod {
                    model: d,
                    item: method,
                } = item
                    && let ExprKind::Field(base, _) = &recv.kind
                    && let Some(reason) = match &base.kind {
                        ExprKind::Deref(inner)
                            if matches!(self.vars.shallow(&inner.ty), Ty::Ref(false, _)) =>
                        {
                            Some("cannot mutate an owned model field through `&self`".to_string())
                        }
                        _ => self.immutable_reason(base),
                    }
                    && (method.receiver == Receiver::RefMut
                        || d.prepared
                            .iter()
                            .any(|p| p.name == method.name && p.receiver == Receiver::RefMut))
                {
                    self.error(
                        codes::IMMUTABLE_ASSIGN,
                        span,
                        format!(
                            "cannot call mutating method `{name}` on owned model field: {reason}"
                        ),
                    );
                    return err_expr(span);
                }
                let turbofish = (!m.args.is_empty()).then_some(m.args);
                return self.native_call_with(
                    namespace,
                    id,
                    item,
                    Some(recv),
                    args,
                    turbofish,
                    span,
                );
            }
        };
        if !args.is_empty() {
            self.error(
                codes::WRONG_ARG_COUNT,
                span,
                format!("`{name}` takes no arguments"),
            );
            return err_expr(span);
        }
        mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace,
                    id,
                    item: entry.item,
                },
                args: vec![recv],
            },
            ret,
            span,
        )
    }

    pub(super) fn mirui_extern_ty(&mut self, name: &str, span: Span) -> Ty {
        match self.cx.catalog.find_type("mirui", name) {
            Some(desc) => Ty::Extern(ExternTy {
                namespace: "mirui",
                desc,
                arg: None,
            }),
            None => {
                self.error(
                    codes::UNKNOWN_TYPE,
                    span,
                    format!("`mirui::{name}` is not described in the API catalog"),
                );
                Ty::Error
            }
        }
    }

    /// Methods of `ModelList<M>` (live owned field or staged local) and
    /// `ModelListHandle<M>` (`parent.items()`, `model!(ModelList<M>)`).
    fn model_list_method(
        &mut self,
        recv: Expr,
        item: Ty,
        handle: bool,
        name: &str,
        args: &[&syn::Expr],
        _expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        let is_live_model_expr = |cx: &Self, e: &Expr| -> bool {
            let ty = cx.shallow(&e.ty);
            if matches!(ty, Ty::Ref(..)) && cx.cx.is_model_ty(ty.peel_refs()) {
                return true;
            }
            if let ExprKind::Deref(inner) = &e.kind {
                let ity = cx.shallow(&inner.ty);
                return matches!(ity, Ty::Ref(..)) && cx.cx.is_model_ty(ity.peel_refs());
            }
            false
        };
        let field_base = match &recv.kind {
            ExprKind::Field(base, _) if is_live_model_expr(self, base) => Some(base.as_ref()),
            ExprKind::Deref(inner) => match &inner.kind {
                ExprKind::Field(base, _) if is_live_model_expr(self, base) => Some(base.as_ref()),
                _ => None,
            },
            _ => None,
        };
        let is_live_field = !handle && field_base.is_some();
        let is_live = handle || is_live_field;

        let check_mut = |cx: &mut Self, recv: &Expr, name: &str| -> bool {
            if handle {
                return true;
            }
            if is_live_field {
                let reason = match &recv.kind {
                    ExprKind::Deref(inner)
                        if matches!(cx.vars.shallow(&inner.ty), Ty::Ref(false, _)) =>
                    {
                        Some("cannot mutate an owned model list through `&`".to_string())
                    }
                    ExprKind::Field(base, _) => match &base.kind {
                        ExprKind::Deref(inner)
                            if matches!(cx.vars.shallow(&inner.ty), Ty::Ref(false, _)) =>
                        {
                            Some("cannot mutate an owned model field through `&self`".to_string())
                        }
                        _ => cx.immutable_reason(base),
                    },
                    _ => cx.immutable_reason(recv),
                };
                if let Some(reason) = reason {
                    cx.error(
                        codes::IMMUTABLE_ASSIGN,
                        span,
                        format!(
                            "cannot call mutating method `{name}` on owned model list: {reason}"
                        ),
                    );
                    return false;
                }
                return true;
            }
            if let Some(reason) = cx.immutable_reason(recv) {
                cx.error(
                    codes::IMMUTABLE_ASSIGN,
                    span,
                    format!("cannot call mutating method `{name}` on `ModelList`: {reason}"),
                );
                return false;
            }
            true
        };

        let check_arity = |cx: &mut Self, want: usize| -> bool {
            if args.len() != want {
                cx.discard_args(args.iter().copied());
                cx.error(
                    codes::WRONG_ARG_COUNT,
                    span,
                    format!(
                        "`{name}` takes {want} argument{}, {} supplied",
                        if want == 1 { "" } else { "s" },
                        args.len()
                    ),
                );
                false
            } else {
                true
            }
        };

        if !is_live {
            // Staged local `ModelList<M>` (e.g. inside `Model::new()`).
            match name {
                "into" if args.is_empty() => return recv,
                "len" => {
                    if !check_arity(self, 0) {
                        return err_expr(span);
                    }
                    let r = self.autoref(recv, false);
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelList::staged_len".into()),
                            args: vec![r],
                        },
                        Ty::usize(),
                        span,
                    );
                }
                "is_empty" => {
                    if !check_arity(self, 0) {
                        return err_expr(span);
                    }
                    let r = self.autoref(recv, false);
                    let len = mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelList::staged_len".into()),
                            args: vec![r],
                        },
                        Ty::usize(),
                        span,
                    );
                    let zero = mk(ExprKind::Lit(Lit::Int(0)), Ty::usize(), span);
                    return mk(
                        ExprKind::Binary(BinOp::Eq, Box::new(len), Box::new(zero)),
                        Ty::Bool,
                        span,
                    );
                }
                "capacity" => {
                    if !check_arity(self, 0) {
                        return err_expr(span);
                    }
                    let r = self.autoref(recv, false);
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelList::staged_capacity".into()),
                            args: vec![r],
                        },
                        Ty::usize(),
                        span,
                    );
                }
                "reserve" => {
                    if !check_arity(self, 1) || !check_mut(self, &recv, name) {
                        return err_expr(span);
                    }
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    let r = self.autoref(recv, true);
                    let add = self.expr_coerce(args[0], &Ty::usize());
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelList::staged_reserve".into()),
                            args: vec![r, add],
                        },
                        Ty::Result(Box::new(Ty::Unit), Box::new(err_ty)),
                        span,
                    );
                }
                "try_push" => {
                    if !check_arity(self, 1) || !check_mut(self, &recv, name) {
                        return err_expr(span);
                    }
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    let id_ty = self.mirui_extern_ty("ModelItemId", span);
                    let r = self.autoref(recv, true);
                    let val = self.expr_coerce(args[0], &item);
                    let item = self.shallow(&item);
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelList::staged_try_push".into()),
                            args: vec![r, val],
                        },
                        Ty::Result(Box::new(id_ty), Box::new(Ty::Tuple(vec![err_ty, item]))),
                        span,
                    );
                }
                "try_insert" => {
                    if !check_arity(self, 2) || !check_mut(self, &recv, name) {
                        return err_expr(span);
                    }
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    let id_ty = self.mirui_extern_ty("ModelItemId", span);
                    let r = self.autoref(recv, true);
                    let idx = self.expr_coerce(args[0], &Ty::usize());
                    let val = self.expr_coerce(args[1], &item);
                    let item = self.shallow(&item);
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelList::staged_try_insert".into()),
                            args: vec![r, idx, val],
                        },
                        Ty::Result(Box::new(id_ty), Box::new(Ty::Tuple(vec![err_ty, item]))),
                        span,
                    );
                }
                "clear" => {
                    if !check_arity(self, 0) || !check_mut(self, &recv, name) {
                        return err_expr(span);
                    }
                    let r = self.autoref(recv, true);
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelList::staged_clear".into()),
                            args: vec![r],
                        },
                        Ty::Unit,
                        span,
                    );
                }
                "swap" => {
                    if !check_arity(self, 2) || !check_mut(self, &recv, name) {
                        return err_expr(span);
                    }
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    let r = self.autoref(recv, true);
                    let a = self.expr_coerce(args[0], &Ty::usize());
                    let b = self.expr_coerce(args[1], &Ty::usize());
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelList::staged_swap".into()),
                            args: vec![r, a, b],
                        },
                        Ty::Result(Box::new(Ty::Unit), Box::new(err_ty)),
                        span,
                    );
                }
                "rotate_left" => {
                    if !check_arity(self, 1) || !check_mut(self, &recv, name) {
                        return err_expr(span);
                    }
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    let r = self.autoref(recv, true);
                    let amount = self.expr_coerce(args[0], &Ty::usize());
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelList::staged_rotate_left".into()),
                            args: vec![r, amount],
                        },
                        Ty::Result(Box::new(Ty::Unit), Box::new(err_ty)),
                        span,
                    );
                }
                _ => {
                    let shown = self.show(&Ty::ModelList(Box::new(item), false));
                    self.discard_args(args.iter().copied());
                    self.error(
                        codes::NO_METHOD,
                        span,
                        format!("no method named `{name}` found for `{shown}`"),
                    );
                    return err_expr(span);
                }
            }
        }

        // Live `ModelList` (either a registered `ModelListHandle<M>` or `self.items` on a live model).
        let list_handle_ty = Ty::ModelList(Box::new(item.clone()), true);
        let mut list_handle = recv.clone();
        while let Ty::Ref(_, inner) = self.shallow(&list_handle.ty) {
            let inner_ty = *inner;
            let sp = list_handle.span;
            list_handle = mk(ExprKind::Deref(Box::new(list_handle)), inner_ty, sp);
        }
        list_handle.ty = list_handle_ty.clone();
        match name {
            "clone" if handle => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                list_handle
            }
            "len" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::len".into()),
                        args: vec![list_handle],
                    },
                    Ty::usize(),
                    span,
                )
            }
            "is_empty" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                let len = mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::len".into()),
                        args: vec![list_handle],
                    },
                    Ty::usize(),
                    span,
                );
                let zero = mk(ExprKind::Lit(Lit::Int(0)), Ty::usize(), span);
                mk(
                    ExprKind::Binary(BinOp::Eq, Box::new(len), Box::new(zero)),
                    Ty::Bool,
                    span,
                )
            }
            "reserve" => {
                if !check_arity(self, 1) || !check_mut(self, &recv, name) {
                    return err_expr(span);
                }
                let err_ty = self.mirui_extern_ty("CollectionError", span);
                let add = self.expr_coerce(args[0], &Ty::usize());
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::reserve".into()),
                        args: vec![list_handle, add],
                    },
                    Ty::Result(Box::new(Ty::Unit), Box::new(err_ty)),
                    span,
                )
            }
            "get" => {
                if !check_arity(self, 1) {
                    return err_expr(span);
                }
                let idx = self.expr_coerce(args[0], &Ty::usize());
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::get".into()),
                        args: vec![list_handle, idx],
                    },
                    Ty::Option(Box::new(Ty::Ref(false, Box::new(item)))),
                    span,
                )
            }
            "get_mut" => {
                if !check_arity(self, 1) || !check_mut(self, &recv, name) {
                    return err_expr(span);
                }
                let idx = self.expr_coerce(args[0], &Ty::usize());
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::get".into()),
                        args: vec![list_handle, idx],
                    },
                    Ty::Option(Box::new(Ty::Ref(true, Box::new(item)))),
                    span,
                )
            }
            "get_by_id" => {
                if !check_arity(self, 1) {
                    return err_expr(span);
                }
                let id_ty = self.mirui_extern_ty("ModelItemId", span);
                let id = self.expr_coerce(args[0], &id_ty);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::get_by_id".into()),
                        args: vec![list_handle, id],
                    },
                    Ty::Option(Box::new(Ty::Ref(false, Box::new(item)))),
                    span,
                )
            }
            "get_by_id_mut" => {
                if !check_arity(self, 1) || !check_mut(self, &recv, name) {
                    return err_expr(span);
                }
                let id_ty = self.mirui_extern_ty("ModelItemId", span);
                let id = self.expr_coerce(args[0], &id_ty);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::get_by_id".into()),
                        args: vec![list_handle, id],
                    },
                    Ty::Option(Box::new(Ty::Ref(true, Box::new(item)))),
                    span,
                )
            }
            "id_of" => {
                if !check_arity(self, 1) {
                    return err_expr(span);
                }
                let id_ty = self.mirui_extern_ty("ModelItemId", span);
                let item_ref = self.expr_coerce(args[0], &Ty::Ref(false, Box::new(item)));
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::id_of".into()),
                        args: vec![list_handle, item_ref],
                    },
                    Ty::Option(Box::new(id_ty)),
                    span,
                )
            }
            "items" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                let items_ty = self.mirui_extern_ty("ListItems", span);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::items".into()),
                        args: vec![list_handle],
                    },
                    items_ty,
                    span,
                )
            }
            "try_push" => {
                if !check_arity(self, 1) || !check_mut(self, &recv, name) {
                    return err_expr(span);
                }
                let err_ty = self.mirui_extern_ty("CollectionError", span);
                let id_ty = self.mirui_extern_ty("ModelItemId", span);
                let val = self.expr_coerce(args[0], &item);
                let item = self.shallow(&item);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::try_push".into()),
                        args: vec![list_handle, val],
                    },
                    Ty::Result(Box::new(id_ty), Box::new(Ty::Tuple(vec![err_ty, item]))),
                    span,
                )
            }
            "try_insert" => {
                if !check_arity(self, 2) || !check_mut(self, &recv, name) {
                    return err_expr(span);
                }
                let err_ty = self.mirui_extern_ty("CollectionError", span);
                let id_ty = self.mirui_extern_ty("ModelItemId", span);
                let idx = self.expr_coerce(args[0], &Ty::usize());
                let val = self.expr_coerce(args[1], &item);
                let item = self.shallow(&item);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::try_insert".into()),
                        args: vec![list_handle, idx, val],
                    },
                    Ty::Result(Box::new(id_ty), Box::new(Ty::Tuple(vec![err_ty, item]))),
                    span,
                )
            }
            "remove" => {
                if !check_arity(self, 1) || !check_mut(self, &recv, name) {
                    return err_expr(span);
                }
                let id_ty = self.mirui_extern_ty("ModelItemId", span);
                let id = self.expr_coerce(args[0], &id_ty);
                let opt = Ty::Option(Box::new(item));
                let ret = if handle {
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    Ty::Result(Box::new(opt), Box::new(err_ty))
                } else {
                    opt
                };
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::remove".into()),
                        args: vec![list_handle, id],
                    },
                    ret,
                    span,
                )
            }
            "clear" => {
                if !check_arity(self, 0) || !check_mut(self, &recv, name) {
                    return err_expr(span);
                }
                let ret = if handle {
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    Ty::Result(Box::new(Ty::Unit), Box::new(err_ty))
                } else {
                    Ty::Unit
                };
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::clear".into()),
                        args: vec![list_handle],
                    },
                    ret,
                    span,
                )
            }
            "swap" => {
                if !check_arity(self, 2) || !check_mut(self, &recv, name) {
                    return err_expr(span);
                }
                let err_ty = self.mirui_extern_ty("CollectionError", span);
                let a = self.expr_coerce(args[0], &Ty::usize());
                let b = self.expr_coerce(args[1], &Ty::usize());
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::swap".into()),
                        args: vec![list_handle, a, b],
                    },
                    Ty::Result(Box::new(Ty::Unit), Box::new(err_ty)),
                    span,
                )
            }
            "move_to" => {
                if !check_arity(self, 2) || !check_mut(self, &recv, name) {
                    return err_expr(span);
                }
                let err_ty = self.mirui_extern_ty("CollectionError", span);
                let id_ty = self.mirui_extern_ty("ModelItemId", span);
                let id = self.expr_coerce(args[0], &id_ty);
                let idx = self.expr_coerce(args[1], &Ty::usize());
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::move_to".into()),
                        args: vec![list_handle, id, idx],
                    },
                    Ty::Result(Box::new(Ty::Unit), Box::new(err_ty)),
                    span,
                )
            }
            "rotate_left" => {
                if !check_arity(self, 1) || !check_mut(self, &recv, name) {
                    return err_expr(span);
                }
                let err_ty = self.mirui_extern_ty("CollectionError", span);
                let amount = self.expr_coerce(args[0], &Ty::usize());
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::rotate_left".into()),
                        args: vec![list_handle, amount],
                    },
                    Ty::Result(Box::new(Ty::Unit), Box::new(err_ty)),
                    span,
                )
            }
            "retain" => {
                if !check_arity(self, 1) || !check_mut(self, &recv, name) {
                    return err_expr(span);
                }
                let sp = proc_macro2::Span::call_site();
                let item_ident = self.fresh_ident("item");
                let pred =
                    match super::builtin::inline_call(args[0], &[quote::quote!(#item_ident)], sp) {
                        Ok(e) => e,
                        Err(m) => return self.closure_arg_error(span, m),
                    };
                let list_ident = self.fresh_ident("list");
                let keep_ty = Ty::Vec(Box::new(Ty::Bool));
                let keep_syn: syn::Expr = match syn::parse2(quote::quote_spanned!(sp=> {
                    let __len: usize = #list_ident.len();
                    let mut __keep: Vec<bool> = Vec::with_capacity(__len);
                    let mut __i: usize = 0;
                    while __i < __len {
                        if let Some(#item_ident) = #list_ident.get(__i) {
                            let __ok: bool = #pred;
                            __keep.push(__ok);
                        }
                        __i += 1;
                    }
                    __keep
                })) {
                    Ok(e) => e,
                    Err(e) => {
                        self.error(
                            codes::UNSUPPORTED_EXPR,
                            span,
                            format!("internal expansion error: {e}"),
                        );
                        return err_expr(span);
                    }
                };
                let ret = if handle {
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    Ty::Result(Box::new(Ty::Unit), Box::new(err_ty))
                } else {
                    Ty::Unit
                };
                self.scopes.push(Vec::new());
                let (bind_list, list_local) = self.temp_stmt(&list_ident, list_handle, false);
                let keep = self.expr_coerce(&keep_syn, &keep_ty);
                self.scopes.pop();
                let retain_call = mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::retain".into()),
                        args: vec![mk(ExprKind::Local(list_local), list_handle_ty, span), keep],
                    },
                    ret.clone(),
                    span,
                );
                mk(
                    ExprKind::Block(Block {
                        stmts: vec![bind_list],
                        tail: Some(Box::new(retain_call)),
                    }),
                    ret,
                    span,
                )
            }
            _ => {
                let shown = self.show(&list_handle_ty);
                self.discard_args(args.iter().copied());
                self.error(
                    codes::NO_METHOD,
                    span,
                    format!("no method named `{name}` found for `{shown}`"),
                );
                err_expr(span)
            }
        }
    }

    /// Check a borrowed key argument for `ModelMap` / `ModelSet` lookups
    /// (`get`, `get_mut`, `contains_key`, `contains`, `remove`). Accepts `&K`,
    /// and when `K == String` accepts `&str` / `&String`.
    fn check_collection_borrowed_key(&mut self, arg: &syn::Expr, key: &Ty) -> Expr {
        let key = self.shallow(key);
        if key == Ty::String {
            let str_ref = Ty::Ref(false, Box::new(Ty::Str));
            self.expr_coerce(arg, &str_ref)
        } else {
            let key_ref = Ty::Ref(false, Box::new(key));
            self.expr_coerce(arg, &key_ref)
        }
    }

    /// Whether `recv` refers to a live owned collection field on a `#[model]`
    /// (as opposed to a staged local variable inside `Model::new()`).
    fn is_live_collection_field(&self, recv: &Expr, handle: bool) -> bool {
        if handle {
            return false;
        }
        let is_live_model_expr = |e: &Expr| -> bool {
            let ty = self.shallow(&e.ty);
            if matches!(ty, Ty::Ref(..)) && self.cx.is_model_ty(ty.peel_refs()) {
                return true;
            }
            if let ExprKind::Deref(inner) = &e.kind {
                let ity = self.shallow(&inner.ty);
                return matches!(ity, Ty::Ref(..)) && self.cx.is_model_ty(ity.peel_refs());
            }
            false
        };
        match &recv.kind {
            ExprKind::Field(base, _) => is_live_model_expr(base),
            ExprKind::Deref(inner) => match &inner.kind {
                ExprKind::Field(base, _) => is_live_model_expr(base),
                _ => false,
            },
            _ => false,
        }
    }

    fn check_collection_mut(
        &mut self,
        recv: &Expr,
        handle: bool,
        is_live_field: bool,
        kind_label: &str,
        type_label: &str,
        name: &str,
        span: Span,
    ) -> bool {
        if handle {
            return true;
        }
        if is_live_field {
            let reason = match &recv.kind {
                ExprKind::Deref(inner)
                    if matches!(self.vars.shallow(&inner.ty), Ty::Ref(false, _)) =>
                {
                    Some(format!("cannot mutate an owned {kind_label} through `&`"))
                }
                ExprKind::Field(base, _) => match &base.kind {
                    ExprKind::Deref(inner)
                        if matches!(self.vars.shallow(&inner.ty), Ty::Ref(false, _)) =>
                    {
                        Some("cannot mutate an owned model field through `&self`".to_string())
                    }
                    _ => self.immutable_reason(base),
                },
                _ => self.immutable_reason(recv),
            };
            if let Some(reason) = reason {
                self.error(
                    codes::IMMUTABLE_ASSIGN,
                    span,
                    format!("cannot call mutating method `{name}` on owned {kind_label}: {reason}"),
                );
                return false;
            }
            return true;
        }
        if let Some(reason) = self.immutable_reason(recv) {
            self.error(
                codes::IMMUTABLE_ASSIGN,
                span,
                format!("cannot call mutating method `{name}` on `{type_label}`: {reason}"),
            );
            return false;
        }
        true
    }

    /// Methods of `ModelMap<K, M>` (live owned field or staged local) and
    /// `ModelMapHandle<K, M>` (`parent.map()`, `model!(ModelMap<K, M>)`).
    #[allow(clippy::too_many_arguments)]
    fn model_map_method(
        &mut self,
        recv: Expr,
        key: Ty,
        item: Ty,
        handle: bool,
        name: &str,
        args: &[&syn::Expr],
        _expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        let is_live_field = self.is_live_collection_field(&recv, handle);
        let is_live = handle || is_live_field;
        let check_arity = |cx: &mut Self, want: usize| -> bool {
            if args.len() != want {
                cx.discard_args(args.iter().copied());
                cx.error(
                    codes::WRONG_ARG_COUNT,
                    span,
                    format!(
                        "`{name}` takes {want} argument{}, {} supplied",
                        if want == 1 { "" } else { "s" },
                        args.len()
                    ),
                );
                false
            } else {
                true
            }
        };

        if !is_live {
            match name {
                "into" if args.is_empty() => return recv,
                "len" => {
                    if !check_arity(self, 0) {
                        return err_expr(span);
                    }
                    let r = self.autoref(recv, false);
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelMap::staged_len".into()),
                            args: vec![r],
                        },
                        Ty::usize(),
                        span,
                    );
                }
                "is_empty" => {
                    if !check_arity(self, 0) {
                        return err_expr(span);
                    }
                    let r = self.autoref(recv, false);
                    let len = mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelMap::staged_len".into()),
                            args: vec![r],
                        },
                        Ty::usize(),
                        span,
                    );
                    let zero = mk(ExprKind::Lit(Lit::Int(0)), Ty::usize(), span);
                    return mk(
                        ExprKind::Binary(BinOp::Eq, Box::new(len), Box::new(zero)),
                        Ty::Bool,
                        span,
                    );
                }
                "capacity" => {
                    if !check_arity(self, 0) {
                        return err_expr(span);
                    }
                    let r = self.autoref(recv, false);
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelMap::staged_capacity".into()),
                            args: vec![r],
                        },
                        Ty::usize(),
                        span,
                    );
                }
                "reserve" => {
                    if !check_arity(self, 1)
                        || !self.check_collection_mut(
                            &recv,
                            handle,
                            is_live_field,
                            "model map",
                            "ModelMap",
                            name,
                            span,
                        )
                    {
                        return err_expr(span);
                    }
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    let r = self.autoref(recv, true);
                    let add = self.expr_coerce(args[0], &Ty::usize());
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelMap::staged_reserve".into()),
                            args: vec![r, add],
                        },
                        Ty::Result(Box::new(Ty::Unit), Box::new(err_ty)),
                        span,
                    );
                }
                "try_insert" | "insert" => {
                    if !check_arity(self, 2)
                        || !self.check_collection_mut(
                            &recv,
                            handle,
                            is_live_field,
                            "model map",
                            "ModelMap",
                            name,
                            span,
                        )
                    {
                        return err_expr(span);
                    }
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    let id_ty = self.mirui_extern_ty("ModelItemId", span);
                    let r = self.autoref(recv, true);
                    let k = self.expr_coerce(args[0], &key);
                    let v = self.expr_coerce(args[1], &item);
                    let key = self.shallow(&key);
                    let item = self.shallow(&item);
                    let ok_ty = Ty::Tuple(vec![id_ty, Ty::Option(Box::new(item.clone()))]);
                    let err_tuple = Ty::Tuple(vec![err_ty, key, item]);
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelMap::staged_try_insert".into()),
                            args: vec![r, k, v],
                        },
                        Ty::Result(Box::new(ok_ty), Box::new(err_tuple)),
                        span,
                    );
                }
                "clear" => {
                    if !check_arity(self, 0)
                        || !self.check_collection_mut(
                            &recv,
                            handle,
                            is_live_field,
                            "model map",
                            "ModelMap",
                            name,
                            span,
                        )
                    {
                        return err_expr(span);
                    }
                    let r = self.autoref(recv, true);
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelMap::staged_clear".into()),
                            args: vec![r],
                        },
                        Ty::Unit,
                        span,
                    );
                }
                _ => {
                    let shown = self.show(&Ty::ModelMap(Box::new(key), Box::new(item), false));
                    self.discard_args(args.iter().copied());
                    self.error(
                        codes::NO_METHOD,
                        span,
                        format!("no method named `{name}` found for `{shown}`"),
                    );
                    return err_expr(span);
                }
            }
        }

        // Live `ModelMap` (either a `ModelMapHandle<K, M>` or `self.map` on a live model).
        let map_handle_ty = Ty::ModelMap(Box::new(key.clone()), Box::new(item.clone()), true);
        let mut map_handle = recv.clone();
        while let Ty::Ref(_, inner) = self.shallow(&map_handle.ty) {
            let inner_ty = *inner;
            let sp = map_handle.span;
            map_handle = mk(ExprKind::Deref(Box::new(map_handle)), inner_ty, sp);
        }
        map_handle.ty = map_handle_ty.clone();
        match name {
            "clone" if handle => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                map_handle
            }
            "len" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::len".into()),
                        args: vec![map_handle],
                    },
                    Ty::usize(),
                    span,
                )
            }
            "is_empty" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::is_empty".into()),
                        args: vec![map_handle],
                    },
                    Ty::Bool,
                    span,
                )
            }
            "capacity" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::capacity".into()),
                        args: vec![map_handle],
                    },
                    Ty::usize(),
                    span,
                )
            }
            "reserve" => {
                if !check_arity(self, 1)
                    || !self.check_collection_mut(
                        &recv,
                        handle,
                        is_live_field,
                        "model map",
                        "ModelMap",
                        name,
                        span,
                    )
                {
                    return err_expr(span);
                }
                let err_ty = self.mirui_extern_ty("CollectionError", span);
                let add = self.expr_coerce(args[0], &Ty::usize());
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::reserve".into()),
                        args: vec![map_handle, add],
                    },
                    Ty::Result(Box::new(Ty::Unit), Box::new(err_ty)),
                    span,
                )
            }
            "contains_key" => {
                if !check_arity(self, 1) {
                    return err_expr(span);
                }
                let k = self.check_collection_borrowed_key(args[0], &key);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::contains_key".into()),
                        args: vec![map_handle, k],
                    },
                    Ty::Bool,
                    span,
                )
            }
            "get" => {
                if !check_arity(self, 1) {
                    return err_expr(span);
                }
                let k = self.check_collection_borrowed_key(args[0], &key);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::get".into()),
                        args: vec![map_handle, k],
                    },
                    Ty::Option(Box::new(Ty::Ref(false, Box::new(item)))),
                    span,
                )
            }
            "get_mut" => {
                if !check_arity(self, 1)
                    || !self.check_collection_mut(
                        &recv,
                        handle,
                        is_live_field,
                        "model map",
                        "ModelMap",
                        name,
                        span,
                    )
                {
                    return err_expr(span);
                }
                let k = self.check_collection_borrowed_key(args[0], &key);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::get".into()),
                        args: vec![map_handle, k],
                    },
                    Ty::Option(Box::new(Ty::Ref(true, Box::new(item)))),
                    span,
                )
            }
            "get_by_id" => {
                if !check_arity(self, 1) {
                    return err_expr(span);
                }
                let id_ty = self.mirui_extern_ty("ModelItemId", span);
                let id = self.expr_coerce(args[0], &id_ty);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::get_by_id".into()),
                        args: vec![map_handle, id],
                    },
                    Ty::Option(Box::new(Ty::Ref(false, Box::new(item)))),
                    span,
                )
            }
            "get_by_id_mut" => {
                if !check_arity(self, 1)
                    || !self.check_collection_mut(
                        &recv,
                        handle,
                        is_live_field,
                        "model map",
                        "ModelMap",
                        name,
                        span,
                    )
                {
                    return err_expr(span);
                }
                let id_ty = self.mirui_extern_ty("ModelItemId", span);
                let id = self.expr_coerce(args[0], &id_ty);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::get_by_id".into()),
                        args: vec![map_handle, id],
                    },
                    Ty::Option(Box::new(Ty::Ref(true, Box::new(item)))),
                    span,
                )
            }
            "id_of" => {
                if !check_arity(self, 1) {
                    return err_expr(span);
                }
                let id_ty = self.mirui_extern_ty("ModelItemId", span);
                let item_ref = self.expr_coerce(args[0], &Ty::Ref(false, Box::new(item)));
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::id_of".into()),
                        args: vec![map_handle, item_ref],
                    },
                    Ty::Option(Box::new(id_ty)),
                    span,
                )
            }
            "key_at" => {
                if !check_arity(self, 1) {
                    return err_expr(span);
                }
                let idx = self.expr_coerce(args[0], &Ty::usize());
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::key_at".into()),
                        args: vec![map_handle, idx],
                    },
                    Ty::Option(Box::new(key)),
                    span,
                )
            }
            "value_at" => {
                if !check_arity(self, 1) {
                    return err_expr(span);
                }
                let idx = self.expr_coerce(args[0], &Ty::usize());
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::value_at".into()),
                        args: vec![map_handle, idx],
                    },
                    Ty::Option(Box::new(Ty::Ref(false, Box::new(item)))),
                    span,
                )
            }
            "value_at_mut" => {
                if !check_arity(self, 1)
                    || !self.check_collection_mut(
                        &recv,
                        handle,
                        is_live_field,
                        "model map",
                        "ModelMap",
                        name,
                        span,
                    )
                {
                    return err_expr(span);
                }
                let idx = self.expr_coerce(args[0], &Ty::usize());
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::value_at".into()),
                        args: vec![map_handle, idx],
                    },
                    Ty::Option(Box::new(Ty::Ref(true, Box::new(item)))),
                    span,
                )
            }
            "keys" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::keys".into()),
                        args: vec![map_handle],
                    },
                    Ty::Vec(Box::new(key)),
                    span,
                )
            }
            "values" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::values".into()),
                        args: vec![map_handle],
                    },
                    Ty::Vec(Box::new(Ty::Ref(false, Box::new(item)))),
                    span,
                )
            }
            "entries" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::entries".into()),
                        args: vec![map_handle],
                    },
                    Ty::Vec(Box::new(Ty::Tuple(vec![
                        key,
                        Ty::Ref(false, Box::new(item)),
                    ]))),
                    span,
                )
            }
            "items" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                let items_ty = self.mirui_extern_ty("ListItems", span);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::items".into()),
                        args: vec![map_handle],
                    },
                    items_ty,
                    span,
                )
            }
            "try_insert" | "insert" => {
                if !check_arity(self, 2)
                    || !self.check_collection_mut(
                        &recv,
                        handle,
                        is_live_field,
                        "model map",
                        "ModelMap",
                        name,
                        span,
                    )
                {
                    return err_expr(span);
                }
                let err_ty = self.mirui_extern_ty("CollectionError", span);
                let id_ty = self.mirui_extern_ty("ModelItemId", span);
                let k = self.expr_coerce(args[0], &key);
                let v = self.expr_coerce(args[1], &item);
                let key = self.shallow(&key);
                let item = self.shallow(&item);
                let ok_ty = Ty::Tuple(vec![id_ty, Ty::Option(Box::new(item.clone()))]);
                let err_tuple = Ty::Tuple(vec![err_ty, key, item]);
                let intr = if name == "insert" {
                    "ModelMap::insert"
                } else {
                    "ModelMap::try_insert"
                };
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic(intr.into()),
                        args: vec![map_handle, k, v],
                    },
                    Ty::Result(Box::new(ok_ty), Box::new(err_tuple)),
                    span,
                )
            }
            "remove" => {
                if !check_arity(self, 1)
                    || !self.check_collection_mut(
                        &recv,
                        handle,
                        is_live_field,
                        "model map",
                        "ModelMap",
                        name,
                        span,
                    )
                {
                    return err_expr(span);
                }
                let k = self.check_collection_borrowed_key(args[0], &key);
                let opt = Ty::Option(Box::new(item));
                let ret = if handle {
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    Ty::Result(Box::new(opt), Box::new(err_ty))
                } else {
                    opt
                };
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::remove".into()),
                        args: vec![map_handle, k],
                    },
                    ret,
                    span,
                )
            }
            "clear" => {
                if !check_arity(self, 0)
                    || !self.check_collection_mut(
                        &recv,
                        handle,
                        is_live_field,
                        "model map",
                        "ModelMap",
                        name,
                        span,
                    )
                {
                    return err_expr(span);
                }
                let ret = if handle {
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    Ty::Result(Box::new(Ty::Unit), Box::new(err_ty))
                } else {
                    Ty::Unit
                };
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::clear".into()),
                        args: vec![map_handle],
                    },
                    ret,
                    span,
                )
            }
            "retain" => {
                if !check_arity(self, 1)
                    || !self.check_collection_mut(
                        &recv,
                        handle,
                        is_live_field,
                        "model map",
                        "ModelMap",
                        name,
                        span,
                    )
                {
                    return err_expr(span);
                }
                let sp = proc_macro2::Span::call_site();
                let key_ident = self.fresh_ident("key");
                let item_ident = self.fresh_ident("item");
                let pred = match super::builtin::inline_call(
                    args[0],
                    &[quote::quote!(#key_ident), quote::quote!(#item_ident)],
                    sp,
                ) {
                    Ok(e) => e,
                    Err(m) => return self.closure_arg_error(span, m),
                };
                let map_ident = self.fresh_ident("map");
                let entries_ident = self.fresh_ident("entries");
                let entries_ty = Ty::Vec(Box::new(Ty::Tuple(vec![
                    key.clone(),
                    Ty::Ref(false, Box::new(item.clone())),
                ])));
                let keep_ty = Ty::Vec(Box::new(Ty::Bool));
                let keep_syn: syn::Expr = match syn::parse2(quote::quote_spanned!(sp=> {
                    let __len: usize = #entries_ident.len();
                    let mut __keep: Vec<bool> = Vec::with_capacity(__len);
                    let mut __i: usize = 0;
                    while __i < __len {
                        let #key_ident = &#entries_ident[__i].0;
                        let #item_ident = #entries_ident[__i].1;
                        let __ok: bool = #pred;
                        __keep.push(__ok);
                        __i += 1;
                    }
                    __keep
                })) {
                    Ok(e) => e,
                    Err(e) => {
                        self.error(
                            codes::UNSUPPORTED_EXPR,
                            span,
                            format!("internal expansion error: {e}"),
                        );
                        return err_expr(span);
                    }
                };
                let ret = if handle {
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    Ty::Result(Box::new(Ty::Unit), Box::new(err_ty))
                } else {
                    Ty::Unit
                };
                self.scopes.push(Vec::new());
                let (bind_map, map_local) = self.temp_stmt(&map_ident, map_handle, false);
                let entries_call = mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::entries".into()),
                        args: vec![mk(ExprKind::Local(map_local), map_handle_ty.clone(), span)],
                    },
                    entries_ty,
                    span,
                );
                let (bind_entries, _) = self.temp_stmt(&entries_ident, entries_call, false);
                let keep = self.expr_coerce(&keep_syn, &keep_ty);
                self.scopes.pop();
                let retain_call = mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::retain".into()),
                        args: vec![mk(ExprKind::Local(map_local), map_handle_ty, span), keep],
                    },
                    ret.clone(),
                    span,
                );
                mk(
                    ExprKind::Block(Block {
                        stmts: vec![bind_map, bind_entries],
                        tail: Some(Box::new(retain_call)),
                    }),
                    ret,
                    span,
                )
            }
            "for_each" => {
                if !check_arity(self, 1) {
                    return err_expr(span);
                }
                let sp = proc_macro2::Span::call_site();
                let key_ident = self.fresh_ident("key");
                let item_ident = self.fresh_ident("item");
                let body = match super::builtin::inline_call(
                    args[0],
                    &[quote::quote!(#key_ident), quote::quote!(#item_ident)],
                    sp,
                ) {
                    Ok(e) => e,
                    Err(m) => return self.closure_arg_error(span, m),
                };
                let entries_ident = self.fresh_ident("entries");
                let entries_ty = Ty::Vec(Box::new(Ty::Tuple(vec![
                    key.clone(),
                    Ty::Ref(false, Box::new(item.clone())),
                ])));
                let loop_syn: syn::Expr = match syn::parse2(quote::quote_spanned!(sp=> {
                    let __len: usize = #entries_ident.len();
                    let mut __i: usize = 0;
                    while __i < __len {
                        let #key_ident = &#entries_ident[__i].0;
                        let #item_ident = #entries_ident[__i].1;
                        #body;
                        __i += 1;
                    }
                })) {
                    Ok(e) => e,
                    Err(e) => {
                        self.error(
                            codes::UNSUPPORTED_EXPR,
                            span,
                            format!("internal expansion error: {e}"),
                        );
                        return err_expr(span);
                    }
                };
                self.scopes.push(Vec::new());
                let entries_call = mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::entries".into()),
                        args: vec![map_handle],
                    },
                    entries_ty,
                    span,
                );
                let (bind_entries, _) = self.temp_stmt(&entries_ident, entries_call, false);
                let loop_expr = self.expr_coerce(&loop_syn, &Ty::Unit);
                self.scopes.pop();
                mk(
                    ExprKind::Block(Block {
                        stmts: vec![bind_entries],
                        tail: Some(Box::new(loop_expr)),
                    }),
                    Ty::Unit,
                    span,
                )
            }
            _ => {
                let shown = self.show(&map_handle_ty);
                self.discard_args(args.iter().copied());
                self.error(
                    codes::NO_METHOD,
                    span,
                    format!("no method named `{name}` found for `{shown}`"),
                );
                err_expr(span)
            }
        }
    }

    /// Methods of `ModelSet<K>` (live owned field or staged local) and
    /// `ModelSetHandle<K>` (`parent.set()`, `model!(ModelSet<K>)`).
    #[allow(clippy::too_many_arguments)]
    fn model_set_method(
        &mut self,
        recv: Expr,
        key: Ty,
        handle: bool,
        name: &str,
        args: &[&syn::Expr],
        _expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        let is_live_field = self.is_live_collection_field(&recv, handle);
        let is_live = handle || is_live_field;
        let check_arity = |cx: &mut Self, want: usize| -> bool {
            if args.len() != want {
                cx.discard_args(args.iter().copied());
                cx.error(
                    codes::WRONG_ARG_COUNT,
                    span,
                    format!(
                        "`{name}` takes {want} argument{}, {} supplied",
                        if want == 1 { "" } else { "s" },
                        args.len()
                    ),
                );
                false
            } else {
                true
            }
        };

        if !is_live {
            match name {
                "into" if args.is_empty() => return recv,
                "len" => {
                    if !check_arity(self, 0) {
                        return err_expr(span);
                    }
                    let r = self.autoref(recv, false);
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelSet::staged_len".into()),
                            args: vec![r],
                        },
                        Ty::usize(),
                        span,
                    );
                }
                "is_empty" => {
                    if !check_arity(self, 0) {
                        return err_expr(span);
                    }
                    let r = self.autoref(recv, false);
                    let len = mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelSet::staged_len".into()),
                            args: vec![r],
                        },
                        Ty::usize(),
                        span,
                    );
                    let zero = mk(ExprKind::Lit(Lit::Int(0)), Ty::usize(), span);
                    return mk(
                        ExprKind::Binary(BinOp::Eq, Box::new(len), Box::new(zero)),
                        Ty::Bool,
                        span,
                    );
                }
                "capacity" => {
                    if !check_arity(self, 0) {
                        return err_expr(span);
                    }
                    let r = self.autoref(recv, false);
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelSet::staged_capacity".into()),
                            args: vec![r],
                        },
                        Ty::usize(),
                        span,
                    );
                }
                "reserve" => {
                    if !check_arity(self, 1)
                        || !self.check_collection_mut(
                            &recv,
                            handle,
                            is_live_field,
                            "model set",
                            "ModelSet",
                            name,
                            span,
                        )
                    {
                        return err_expr(span);
                    }
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    let r = self.autoref(recv, true);
                    let add = self.expr_coerce(args[0], &Ty::usize());
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelSet::staged_reserve".into()),
                            args: vec![r, add],
                        },
                        Ty::Result(Box::new(Ty::Unit), Box::new(err_ty)),
                        span,
                    );
                }
                "try_insert" | "insert" => {
                    if !check_arity(self, 1)
                        || !self.check_collection_mut(
                            &recv,
                            handle,
                            is_live_field,
                            "model set",
                            "ModelSet",
                            name,
                            span,
                        )
                    {
                        return err_expr(span);
                    }
                    let err_ty = self.mirui_extern_ty("CollectionError", span);
                    let r = self.autoref(recv, true);
                    let k = self.expr_coerce(args[0], &key);
                    let key = self.shallow(&key);
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelSet::staged_try_insert".into()),
                            args: vec![r, k],
                        },
                        Ty::Result(Box::new(Ty::Bool), Box::new(Ty::Tuple(vec![err_ty, key]))),
                        span,
                    );
                }
                "clear" => {
                    if !check_arity(self, 0)
                        || !self.check_collection_mut(
                            &recv,
                            handle,
                            is_live_field,
                            "model set",
                            "ModelSet",
                            name,
                            span,
                        )
                    {
                        return err_expr(span);
                    }
                    let r = self.autoref(recv, true);
                    return mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("ModelSet::staged_clear".into()),
                            args: vec![r],
                        },
                        Ty::Unit,
                        span,
                    );
                }
                _ => {
                    let shown = self.show(&Ty::ModelSet(Box::new(key), false));
                    self.discard_args(args.iter().copied());
                    self.error(
                        codes::NO_METHOD,
                        span,
                        format!("no method named `{name}` found for `{shown}`"),
                    );
                    return err_expr(span);
                }
            }
        }

        // Live `ModelSet` (either a `ModelSetHandle<K>` or `self.set` on a live model).
        let set_handle_ty = Ty::ModelSet(Box::new(key.clone()), true);
        let mut set_handle = recv.clone();
        while let Ty::Ref(_, inner) = self.shallow(&set_handle.ty) {
            let inner_ty = *inner;
            let sp = set_handle.span;
            set_handle = mk(ExprKind::Deref(Box::new(set_handle)), inner_ty, sp);
        }
        set_handle.ty = set_handle_ty.clone();
        match name {
            "clone" if handle => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                set_handle
            }
            "len" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::len".into()),
                        args: vec![set_handle],
                    },
                    Ty::usize(),
                    span,
                )
            }
            "is_empty" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::is_empty".into()),
                        args: vec![set_handle],
                    },
                    Ty::Bool,
                    span,
                )
            }
            "capacity" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::capacity".into()),
                        args: vec![set_handle],
                    },
                    Ty::usize(),
                    span,
                )
            }
            "contains" => {
                if !check_arity(self, 1) {
                    return err_expr(span);
                }
                let k = self.check_collection_borrowed_key(args[0], &key);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::contains".into()),
                        args: vec![set_handle, k],
                    },
                    Ty::Bool,
                    span,
                )
            }
            "key_at" => {
                if !check_arity(self, 1) {
                    return err_expr(span);
                }
                let idx = self.expr_coerce(args[0], &Ty::usize());
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::key_at".into()),
                        args: vec![set_handle, idx],
                    },
                    Ty::Option(Box::new(key)),
                    span,
                )
            }
            "keys" | "to_vec" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::keys".into()),
                        args: vec![set_handle],
                    },
                    Ty::Vec(Box::new(key)),
                    span,
                )
            }
            "values" => {
                if !check_arity(self, 0) {
                    return err_expr(span);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::values".into()),
                        args: vec![set_handle],
                    },
                    Ty::Vec(Box::new(key)),
                    span,
                )
            }
            "reserve" => {
                if !check_arity(self, 1)
                    || !self.check_collection_mut(
                        &recv,
                        handle,
                        is_live_field,
                        "model set",
                        "ModelSet",
                        name,
                        span,
                    )
                {
                    return err_expr(span);
                }
                let err_ty = self.mirui_extern_ty("CollectionError", span);
                let add = self.expr_coerce(args[0], &Ty::usize());
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::reserve".into()),
                        args: vec![set_handle, add],
                    },
                    Ty::Result(Box::new(Ty::Unit), Box::new(err_ty)),
                    span,
                )
            }
            "try_insert" | "insert" => {
                if !check_arity(self, 1)
                    || !self.check_collection_mut(
                        &recv,
                        handle,
                        is_live_field,
                        "model set",
                        "ModelSet",
                        name,
                        span,
                    )
                {
                    return err_expr(span);
                }
                let err_ty = self.mirui_extern_ty("CollectionError", span);
                let k = self.expr_coerce(args[0], &key);
                let key = self.shallow(&key);
                let intr = if name == "insert" {
                    "ModelSet::insert"
                } else {
                    "ModelSet::try_insert"
                };
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic(intr.into()),
                        args: vec![set_handle, k],
                    },
                    Ty::Result(Box::new(Ty::Bool), Box::new(Ty::Tuple(vec![err_ty, key]))),
                    span,
                )
            }
            "remove" => {
                if !check_arity(self, 1)
                    || !self.check_collection_mut(
                        &recv,
                        handle,
                        is_live_field,
                        "model set",
                        "ModelSet",
                        name,
                        span,
                    )
                {
                    return err_expr(span);
                }
                let k = self.check_collection_borrowed_key(args[0], &key);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::remove".into()),
                        args: vec![set_handle, k],
                    },
                    Ty::Bool,
                    span,
                )
            }
            "clear" => {
                if !check_arity(self, 0)
                    || !self.check_collection_mut(
                        &recv,
                        handle,
                        is_live_field,
                        "model set",
                        "ModelSet",
                        name,
                        span,
                    )
                {
                    return err_expr(span);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::clear".into()),
                        args: vec![set_handle],
                    },
                    Ty::Unit,
                    span,
                )
            }
            "retain" => {
                if !check_arity(self, 1)
                    || !self.check_collection_mut(
                        &recv,
                        handle,
                        is_live_field,
                        "model set",
                        "ModelSet",
                        name,
                        span,
                    )
                {
                    return err_expr(span);
                }
                let sp = proc_macro2::Span::call_site();
                let key_ident = self.fresh_ident("key");
                let pred =
                    match super::builtin::inline_call(args[0], &[quote::quote!(#key_ident)], sp) {
                        Ok(e) => e,
                        Err(m) => return self.closure_arg_error(span, m),
                    };
                let set_ident = self.fresh_ident("set");
                let keys_ident = self.fresh_ident("keys");
                let keys_ty = Ty::Vec(Box::new(key.clone()));
                let keep_ty = Ty::Vec(Box::new(Ty::Bool));
                let keep_syn: syn::Expr = match syn::parse2(quote::quote_spanned!(sp=> {
                    let __len: usize = #keys_ident.len();
                    let mut __keep: Vec<bool> = Vec::with_capacity(__len);
                    let mut __i: usize = 0;
                    while __i < __len {
                        let #key_ident = &#keys_ident[__i];
                        let __ok: bool = #pred;
                        __keep.push(__ok);
                        __i += 1;
                    }
                    __keep
                })) {
                    Ok(e) => e,
                    Err(e) => {
                        self.error(
                            codes::UNSUPPORTED_EXPR,
                            span,
                            format!("internal expansion error: {e}"),
                        );
                        return err_expr(span);
                    }
                };
                self.scopes.push(Vec::new());
                let (bind_set, set_local) = self.temp_stmt(&set_ident, set_handle, false);
                let keys_call = mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::keys".into()),
                        args: vec![mk(ExprKind::Local(set_local), set_handle_ty.clone(), span)],
                    },
                    keys_ty,
                    span,
                );
                let (bind_keys, _) = self.temp_stmt(&keys_ident, keys_call, false);
                let keep = self.expr_coerce(&keep_syn, &keep_ty);
                self.scopes.pop();
                let retain_call = mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::retain".into()),
                        args: vec![mk(ExprKind::Local(set_local), set_handle_ty, span), keep],
                    },
                    Ty::Unit,
                    span,
                );
                mk(
                    ExprKind::Block(Block {
                        stmts: vec![bind_set, bind_keys],
                        tail: Some(Box::new(retain_call)),
                    }),
                    Ty::Unit,
                    span,
                )
            }
            "for_each" => {
                if !check_arity(self, 1) {
                    return err_expr(span);
                }
                let sp = proc_macro2::Span::call_site();
                let key_ident = self.fresh_ident("key");
                let body =
                    match super::builtin::inline_call(args[0], &[quote::quote!(#key_ident)], sp) {
                        Ok(e) => e,
                        Err(m) => return self.closure_arg_error(span, m),
                    };
                let keys_ident = self.fresh_ident("keys");
                let keys_ty = Ty::Vec(Box::new(key.clone()));
                let loop_syn: syn::Expr = match syn::parse2(quote::quote_spanned!(sp=> {
                    let __len: usize = #keys_ident.len();
                    let mut __i: usize = 0;
                    while __i < __len {
                        let #key_ident = &#keys_ident[__i];
                        #body;
                        __i += 1;
                    }
                })) {
                    Ok(e) => e,
                    Err(e) => {
                        self.error(
                            codes::UNSUPPORTED_EXPR,
                            span,
                            format!("internal expansion error: {e}"),
                        );
                        return err_expr(span);
                    }
                };
                self.scopes.push(Vec::new());
                let keys_call = mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::keys".into()),
                        args: vec![set_handle],
                    },
                    keys_ty,
                    span,
                );
                let (bind_keys, _) = self.temp_stmt(&keys_ident, keys_call, false);
                let loop_expr = self.expr_coerce(&loop_syn, &Ty::Unit);
                self.scopes.pop();
                mk(
                    ExprKind::Block(Block {
                        stmts: vec![bind_keys],
                        tail: Some(Box::new(loop_expr)),
                    }),
                    Ty::Unit,
                    span,
                )
            }
            _ => {
                let shown = self.show(&set_handle_ty);
                self.discard_args(args.iter().copied());
                self.error(
                    codes::NO_METHOD,
                    span,
                    format!("no method named `{name}` found for `{shown}`"),
                );
                err_expr(span)
            }
        }
    }

    /// Strip `Ref(Deref(x))` to `x`.
    pub(super) fn reborrow(&mut self, e: Expr, mutable: bool) -> Expr {
        if let ExprKind::Deref(inner) = &e.kind
            && let Ty::Ref(m, _) = self.shallow(&inner.ty)
            && (m || !mutable)
        {
            let mut inner = (**inner).clone();
            if m && !mutable {
                let t = self.shallow(&inner.ty);
                if let Ty::Ref(_, i) = t {
                    inner.ty = Ty::Ref(false, i);
                }
            }
            return inner;
        }
        self.autoref(e, mutable)
    }

    fn finish_method(
        &mut self,
        recv: Expr,
        item: DefId,
        self_ty: Ty,
        args: &[&syn::Expr],
        turbofish: Option<Vec<Ty>>,
        span: Span,
    ) -> Expr {
        let gargs: Vec<Ty> = self
            .cx
            .generic_params(item)
            .iter()
            .map(|_| self.vars.general())
            .collect();
        let sig = self.cx.fn_sig_with(item, Some(&self_ty), &gargs);
        let Some(kind) = sig.receiver else {
            self.error(
                codes::NO_METHOD,
                span,
                format!(
                    "`{}` is an associated function, not a method; call it as `{}::{}(..)`",
                    self.cx.def(item).name,
                    self.cx.ty_name(&self_ty),
                    self.cx.def(item).name
                ),
            );
            return err_expr(span);
        };
        let recv = match kind {
            RecvKind::Value => recv,
            RecvKind::Ref => self.reborrow(recv, false),
            RecvKind::RefMut => self.reborrow(recv, true),
        };
        self.call_fn_with(item, Some(self_ty), Some(recv), args, turbofish, span)
    }

    /// Call a catalog callable; `recv` is the receiver value (auto-ref'd here).
    pub fn native_call(
        &mut self,
        namespace: &'static str,
        id: u16,
        item: CallableRef,
        recv: Option<Expr>,
        args: &[&syn::Expr],
        span: Span,
    ) -> Expr {
        self.native_call_with(namespace, id, item, recv, args, None, span)
    }

    /// [`Self::native_call`] with explicit type arguments, which fill the
    /// erased type parameters of a free function in order.
    #[allow(clippy::too_many_arguments)]
    pub fn native_call_with(
        &mut self,
        namespace: &'static str,
        id: u16,
        item: CallableRef,
        recv: Option<Expr>,
        args: &[&syn::Expr],
        turbofish: Option<Vec<Ty>>,
        span: Span,
    ) -> Expr {
        // A component's constructor `C::new(..)`, described by its
        // parameters alone: it returns the component.
        let ctor;
        let desc = match item {
            CallableRef::Method { item, .. }
            | CallableRef::Fn { item, .. }
            | CallableRef::ModelNew { item, .. }
            | CallableRef::ModelPrepared { item, .. }
            | CallableRef::ModelMethod { item, .. }
            | CallableRef::ComponentBuilder { item, .. }
            | CallableRef::Command(item) => item,
            CallableRef::ComponentNew(c) => {
                ctor = mirui_schema::api::FnDesc {
                    name: "new",
                    receiver: Receiver::None,
                    params: c.params,
                    ret: TyRef::Unit,
                    caps: mirui_schema::api::Caps::PURE,
                    is_const: false,
                    erased: &[],
                };
                &ctor
            }
            CallableRef::Const { item: c, .. } | CallableRef::ModuleConst { item: c, .. } => {
                let ty = self.cx.ty_from_ref(&c.ty, span);
                let read = mk(
                    ExprKind::Call {
                        callee: Callee::Native {
                            namespace,
                            id,
                            item,
                        },
                        args: Vec::new(),
                    },
                    ty.clone(),
                    span,
                );
                // A `static` yields its address; the path names the place.
                return match ty {
                    Ty::Ref(_, inner) if c.is_static => {
                        mk(ExprKind::Deref(Box::new(read)), *inner, span)
                    }
                    _ => read,
                };
            }
            _ => {
                self.error(
                    codes::UNSUPPORTED_EXPR,
                    span,
                    "this catalog entry is not callable here",
                );
                return err_expr(span);
            }
        };
        // Native `style!` builds a constant preset's presence and
        // transitions as `'static` lists; the dynamic expansion calls these
        // builders, so the constant is evaluated where it is used.
        let style_builder = self.style_builders
            && ["with_enter", "with_exit", "with_transition"].contains(&desc.name);
        if self.in_const && !desc.is_const && !style_builder {
            self.error(
                codes::NOT_CONST,
                span,
                format!("cannot call non-const `{}` in a constant", desc.name),
            );
        }
        let mut lowered = Vec::new();
        match (desc.receiver, recv) {
            (Receiver::None, None) => {}
            (Receiver::None, Some(_)) => {
                self.error(
                    codes::NO_METHOD,
                    span,
                    format!("`{}` is an associated function, not a method", desc.name),
                );
                return err_expr(span);
            }
            (_, None) => {
                // `Type::method(recv, ..)` form: the first argument is the receiver.
                if args.is_empty() {
                    self.error(codes::WRONG_ARG_COUNT, span, "missing receiver argument");
                    return err_expr(span);
                }
                let r = self.expr(args[0], None);
                let rest = args[1..].to_vec();
                let r = self.place_auto_deref(r);
                return self.native_call(namespace, id, item, Some(r), &rest, span);
            }
            (Receiver::Value, Some(r)) => lowered.push(r),
            (Receiver::Ref, Some(r)) => lowered.push(self.reborrow(r, false)),
            (Receiver::RefMut, Some(r)) => lowered.push(self.reborrow(r, true)),
        }
        if desc.params.len() != args.len() {
            self.error(
                codes::WRONG_ARG_COUNT,
                span,
                format!(
                    "`{}` takes {} argument(s) but {} were supplied",
                    desc.name,
                    desc.params.len(),
                    args.len()
                ),
            );
            return err_expr(span);
        }
        let mut closures = self.native_closures(desc);
        if let Some(given) = turbofish {
            if given.len() != closures.erased.len() {
                self.error(
                    codes::WRONG_ARG_COUNT,
                    span,
                    format!(
                        "`{}` takes {} type argument(s) but {} were supplied",
                        desc.name,
                        closures.erased.len(),
                        given.len()
                    ),
                );
                return err_expr(span);
            }
            for (var, ty) in closures.erased.iter().zip(&given) {
                self.vars.unify(var, ty);
            }
        }
        for (var, param) in closures.erased.iter().zip(desc.erased) {
            if matches!(param.kind, mirui_schema::api::ParamKind::Value { .. }) {
                self.erased_fills.push((span, var.clone(), desc.name));
            }
        }
        let mut pending = self.pending_arg.take();
        for (a, p) in args.iter().zip(desc.params.iter()) {
            if let Some(value) = pending.take() {
                let t = self.native_ty(&closures, &p.ty, span);
                let value = self.coerce(value, &t);
                lowered.push(match p.ty {
                    TyRef::String => super::expr::literal_string(value),
                    _ => value,
                });
                continue;
            }
            if let Some(c) = self.native_closure_arg(&mut closures, a, &p.ty, span) {
                lowered.push(c);
                continue;
            }
            if let TyRef::Into(target) = p.ty {
                lowered.push(self.native_into_arg(a, target, span));
                continue;
            }
            if let TyRef::IntoIter(elem) = p.ty {
                let elem = self.native_ty(&closures, elem, span);
                lowered.push(self.native_into_iter_arg(a, elem, span));
                continue;
            }
            let mut t = self.native_ty(&closures, &p.ty, span);
            // A framework model parameter (`TextEditing::new(document)`)
            // takes the registered model's handle, not a prepared local.
            if let (TyRef::Named(_), Ty::Model(m)) = (&p.ty, &mut t) {
                m.prepared = false;
            }
            let value = self.expr_coerce(a, &t);
            lowered.push(match p.ty {
                TyRef::String => super::expr::literal_string(value),
                _ => value,
            });
        }
        self.check_closure_borrows(&closures, desc, &lowered);
        let ret = match item {
            CallableRef::ComponentNew(c) => match self.cx.catalog.find_type(namespace, c.name) {
                Some(ty) => self.cx.extern_ty(namespace, ty),
                None => Ty::Error,
            },
            CallableRef::ModelNew { .. } => match self.native_ty(&closures, &desc.ret, span) {
                Ty::Model(mut m) => {
                    m.prepared = true;
                    Ty::Model(m)
                }
                other => other,
            },
            _ => self.native_ty(&closures, &desc.ret, span),
        };
        let call = mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace,
                    id,
                    item,
                },
                args: lowered,
            },
            ret,
            span,
        );
        match desc.ret {
            TyRef::Ref(TyRef::Named(p)) => {
                match self.cx.catalog.find_component(p.namespace, p.name) {
                    Some(entry) => {
                        let comp = NativeComp {
                            namespace: entry.namespace,
                            id: entry.id.unwrap_or(0),
                            desc: entry.item,
                        };
                        self.lent_row(call, comp, span)
                    }
                    None => call,
                }
            }
            _ => call,
        }
    }

    /// A native call returning `&C` for a described component `C` (the
    /// painted entity's `style()`): the reference it returns holds an
    /// entity, and the call is `C`'s row on that entity, read through its
    /// fields as a query row is.
    fn lent_row(&mut self, mut call: Expr, comp: NativeComp, span: Span) -> Expr {
        let Some(entity_ty) = self.entity_ty(span) else {
            return err_expr(span);
        };
        let row_ty = core::mem::replace(&mut call.ty, Ty::Ref(false, Box::new(entity_ty.clone())));
        let held = mk(ExprKind::Deref(Box::new(call)), entity_ty, span);
        let name = self.fresh_ident("row");
        self.scopes.push(Vec::new());
        let (stmt, entity) = self.temp_stmt(&name, held, false);
        self.scopes.pop();
        let row = mk(
            ExprKind::ComponentRow {
                entity,
                comp: CompRef::Native(comp),
            },
            row_ty.clone(),
            span,
        );
        mk(
            ExprKind::Block(Block {
                stmts: vec![stmt],
                tail: Some(Box::new(row)),
            }),
            row_ty,
            span,
        )
    }

    /// `signal.update(f)`: `f` runs on a copy of the value, which is then
    /// set, notifying as native `update` does. Native holds the signal's
    /// borrow while `f` runs, so a closure reading the signal itself would
    /// panic there; it is rejected.
    fn signal_update(&mut self, signal: Expr, f: &syn::Expr, span: Span) -> Expr {
        let reads_itself = match (&self.update_receiver, f) {
            (Some(name), syn::Expr::Closure(c)) => mentions(&c.body, name),
            _ => false,
        };
        if reads_itself {
            self.push_diag(
                crate::diag::Diagnostic::error(
                    codes::UNSUPPORTED_EXPR,
                    span,
                    "this closure uses the signal it updates",
                )
                .help(
                    "native `update` holds the signal's borrow while the closure runs, so \
                     using the signal inside it panics; read the value with `get` before \
                     `update`",
                ),
            );
            return err_expr(span);
        }
        if let syn::Expr::Closure(c) = f {
            let problem = if c.inputs.len() != 1 {
                Some("the closure passed to `update` takes one parameter, `&mut T`")
            } else if let syn::Pat::Type(t) = &c.inputs[0]
                && !matches!(t.ty.as_ref(), syn::Type::Reference(r) if r.mutability.is_some())
            {
                Some("the closure passed to `update` receives `&mut T`")
            } else if !matches!(c.output, syn::ReturnType::Default) {
                Some("the closure passed to `update` must return `()`")
            } else {
                None
            };
            if let Some(message) = problem {
                self.error(codes::TYPE_MISMATCH, span, message);
                return err_expr(span);
            }
        }
        let sp = proc_macro2::Span::call_site();
        let value = quote::quote_spanned!(sp=> &mut __mirui_value);
        let inlined = match super::builtin::inline_call(f, &[value], sp) {
            Ok(e) => e,
            Err(message) => {
                self.error(codes::TYPE_MISMATCH, span, message);
                return err_expr(span);
            }
        };
        let s = proc_macro2::Ident::new("__mirui_signal", sp);
        let signal = self.autoref(signal, false);
        let body: syn::Expr = syn::parse_quote_spanned!(sp=> {
            let mut __mirui_value = #s.get_untracked();
            let __mirui_returned: () = #inlined;
            #s.set(__mirui_value)
        });
        self.with_bindings(vec![(s, signal, false)], &body, Some(&Ty::Unit), span)
    }

    /// `signal.with(f)` for type-erased `Signal<T>`: subscribes via `get()`,
    /// passes `&T` to `f`, and returns its result.
    fn signal_with(
        &mut self,
        signal: Expr,
        f: &syn::Expr,
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        let sp = proc_macro2::Span::call_site();
        let value = quote::quote_spanned!(sp=> &__mirui_value);
        let inlined = match super::builtin::inline_call(f, &[value], sp) {
            Ok(e) => e,
            Err(message) => {
                self.error(codes::TYPE_MISMATCH, span, message);
                return err_expr(span);
            }
        };
        let s = proc_macro2::Ident::new("__mirui_signal", sp);
        let signal = self.autoref(signal, false);
        let body: syn::Expr = syn::parse_quote_spanned!(sp=> {
            let __mirui_value = #s.get();
            #inlined
        });
        self.with_bindings(vec![(s, signal, false)], &body, expected, span)
    }

    /// `Clone::clone(&x)` and friends on built-in Copy types.
    pub fn builtin_trait_call(
        &mut self,
        tr: DefId,
        name: &str,
        self_ty: &Ty,
        receiver: Option<Expr>,
        span: Span,
    ) -> Option<Expr> {
        let lang = self.cx.def(tr).attrs.lang.clone();
        if lang.as_deref() == Some("Clone")
            && name == "clone"
            && self.cx.trait_item(self_ty, "clone").is_none()
        {
            let r = receiver?;
            if self.cx.is_copy(self_ty) {
                return Some(match self.shallow(&r.ty) {
                    Ty::Ref(..) => mk(ExprKind::Deref(Box::new(r)), self_ty.clone(), span),
                    _ => r,
                });
            }
            if matches!(self_ty, Ty::String) {
                return Some(mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("String::clone".into()),
                        args: vec![r],
                    },
                    Ty::String,
                    span,
                ));
            }
            if let Ty::Vec(_) = self_ty {
                return Some(mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("Vec::clone".into()),
                        args: vec![r],
                    },
                    self_ty.clone(),
                    span,
                ));
            }
            if let Ty::Signal(_) = self_ty {
                return Some(mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("Signal::clone_any".into()),
                        args: vec![r],
                    },
                    self_ty.clone(),
                    span,
                ));
            }
            let as_ref = |this: &mut Self, expr: Expr| match this.shallow(&expr.ty) {
                Ty::Ref(..) => expr,
                _ => this.autoref(expr, false),
            };
            if let Ty::Cow(elem) = self_ty {
                let r = as_ref(self, r);
                return Some(self.cow_clone(r, (**elem).clone(), span));
            }
            if let Ty::Extern(x) = self_ty
                && let Some(entry) = self.cx.extern_method(x, "clone")
            {
                let val = match self.shallow(&r.ty) {
                    Ty::Ref(..) => mk(ExprKind::Deref(Box::new(r)), self_ty.clone(), span),
                    _ => r,
                };
                return Some(self.native_call(
                    entry.namespace,
                    entry.id.unwrap_or(0),
                    entry.item,
                    Some(val),
                    &[],
                    span,
                ));
            }
            if matches!(self_ty, Ty::Option(_)) {
                let r = as_ref(self, r);
                let tmp = self.fresh_ident("opt");
                let body: syn::Expr = syn::parse_quote!(match #tmp {
                    Some(x) => Some(Clone::clone(x)),
                    None => None,
                });
                return Some(self.with_bindings(vec![(tmp, r, false)], &body, Some(self_ty), span));
            }
            if matches!(self_ty, Ty::Result(_, _)) {
                let r = as_ref(self, r);
                let tmp = self.fresh_ident("res");
                let body: syn::Expr = syn::parse_quote!(match #tmp {
                    Ok(x) => Ok(Clone::clone(x)),
                    Err(e) => Err(Clone::clone(e)),
                });
                return Some(self.with_bindings(vec![(tmp, r, false)], &body, Some(self_ty), span));
            }
            if let Ty::Tuple(ts) = self_ty {
                let r = as_ref(self, r);
                let tmp = self.fresh_ident("tup");
                let indices: Vec<syn::Index> = (0..ts.len()).map(syn::Index::from).collect();
                let body: syn::Expr = syn::parse_quote!((#(Clone::clone(&#tmp.#indices),)*));
                return Some(self.with_bindings(vec![(tmp, r, false)], &body, Some(self_ty), span));
            }
            if let Ty::Array(_, n) = self_ty {
                let r = as_ref(self, r);
                let tmp = self.fresh_ident("arr");
                let indices: Vec<usize> = (0..*n as usize).collect();
                let body: syn::Expr = syn::parse_quote!([#(Clone::clone(&#tmp[#indices])),*]);
                return Some(self.with_bindings(vec![(tmp, r, false)], &body, Some(self_ty), span));
            }
        }
        if lang.as_deref() == Some("Default")
            && name == "default"
            && self.cx.trait_item(self_ty, "default").is_none()
        {
            return self.default_value(self_ty, span);
        }
        None
    }

    /// `Default::default()` for language types without an impl.
    pub fn default_value(&mut self, ty: &Ty, span: Span) -> Option<Expr> {
        let t = self.shallow(ty);
        Some(match &t {
            Ty::Option(_) => mk(
                ExprKind::LangVariant {
                    variant: 0,
                    value: None,
                },
                t.clone(),
                span,
            ),
            Ty::Vec(_) => mk(ExprKind::VecLit(Vec::new()), t.clone(), span),
            Ty::Cow(elem) => mk(
                ExprKind::LangVariant {
                    variant: 1,
                    value: Some(Box::new(mk(
                        ExprKind::VecLit(Vec::new()),
                        Ty::Vec(elem.clone()),
                        span,
                    ))),
                },
                t.clone(),
                span,
            ),
            Ty::ModelList(_, false) => mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic("ModelList::staged_new".into()),
                    args: Vec::new(),
                },
                t.clone(),
                span,
            ),
            Ty::ModelMap(_, _, false) => mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic("ModelMap::staged_new".into()),
                    args: Vec::new(),
                },
                t.clone(),
                span,
            ),
            Ty::ModelSet(_, false) => mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic("ModelSet::staged_new".into()),
                    args: Vec::new(),
                },
                t.clone(),
                span,
            ),
            Ty::Unit => mk(ExprKind::Lit(Lit::Unit), Ty::Unit, span),
            Ty::Tuple(ts) => {
                let mut vals = Vec::new();
                for x in ts.clone() {
                    vals.push(self.default_of(&x, span)?);
                }
                mk(ExprKind::Tuple(vals), t.clone(), span)
            }
            Ty::Array(e, n) => {
                let v = self.default_of(e, span)?;
                mk(ExprKind::Repeat(Box::new(v), *n), t.clone(), span)
            }
            _ => return None,
        })
    }

    pub fn default_of(&mut self, ty: &Ty, span: Span) -> Option<Expr> {
        let t = self.shallow(ty);
        if let Some((item, _)) = self
            .cx
            .trait_item_in(&t, self.cx.lang_trait("Default"), "default")
        {
            return Some(self.call_fn(item, Some(t), None, &[], span));
        }
        // A native type's described `Default` impl (derived or written).
        if let Ty::Extern(x) = &t
            && let Some(entry) = self.cx.extern_method(x, "default")
        {
            return Some(self.native_call(
                entry.namespace,
                entry.id.unwrap_or(0),
                entry.item,
                None,
                &[],
                span,
            ));
        }
        let r = self.default_value(&t, span);
        if r.is_none() {
            let shown = self.show(&t);
            self.error(
                codes::NO_METHOD,
                span,
                format!("`{shown}` does not implement `Default`"),
            );
        }
        r
    }

    /// `Vec::new()`, `Vec::with_capacity(n)`, `String::new()`-style associated calls on language types.
    /// `T::from(x)` (lossless conversions only, as the standard library
    /// implements `From`) and `T::try_from(x)` between integer types.
    pub fn int_conversion(
        &mut self,
        to: IntTy,
        fallible: bool,
        a: Expr,
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        let at = self.shallow(&a.ty);
        // An unsuffixed literal argument takes `i32`, as rustc's fallback.
        let at = if self.vars.is_int_var(&at) {
            self.vars.unify(&at, &Ty::Int(IntTy::I32));
            Ty::Int(IntTy::I32)
        } else {
            at
        };
        let target = Ty::Int(to);
        let from = match at {
            Ty::Error => return err_expr(span),
            Ty::Int(f) => f,
            Ty::Bool if !fallible => {
                return mk(ExprKind::Cast(Box::new(a)), target, span);
            }
            Ty::Char if !fallible && matches!(to, IntTy::U32 | IntTy::U64) => {
                return mk(ExprKind::Cast(Box::new(a)), target, span);
            }
            other => {
                let shown = self.show(&other);
                self.error(
                    codes::NO_METHOD,
                    span,
                    format!(
                        "`{}::{}` is not implemented for `{shown}`",
                        to.name(),
                        if fallible { "try_from" } else { "from" }
                    ),
                );
                return err_expr(span);
            }
        };
        let (flo, fhi) = from.range();
        let (tlo, thi) = to.range();
        if !fallible {
            // `From` is implemented only where every value fits, and never
            // to or from the pointer-sized types beyond `u16` / `i16`.
            let size = |i: IntTy| matches!(i, IntTy::Usize | IntTy::Isize);
            let lossless = tlo <= flo && fhi <= thi;
            let allowed = from == to
                || lossless
                    && match (size(from), size(to)) {
                        (false, false) => true,
                        (false, true) => matches!(
                            (from, to),
                            (IntTy::U8 | IntTy::U16, IntTy::Usize)
                                | (IntTy::U8 | IntTy::I8 | IntTy::I16, IntTy::Isize)
                        ),
                        _ => false,
                    };
            if !allowed {
                self.push_diag(
                    Diagnostic::error(
                        codes::NO_METHOD,
                        span,
                        format!(
                            "the trait `From<{}>` is not implemented for `{}`",
                            from.name(),
                            to.name()
                        ),
                    )
                    .help(format!("use `{}::try_from(x)` or an `as` cast", to.name())),
                );
                return err_expr(span);
            }
            return mk(ExprKind::Cast(Box::new(a)), target, span);
        }
        let lit = |v: i128| {
            syn::LitInt::new(
                &format!("{v}{}", from.name()),
                proc_macro2::Span::call_site(),
            )
        };
        let mut checks = Vec::new();
        let v = self.fresh_ident("value");
        if tlo > flo {
            let l = lit(tlo);
            checks.push(quote::quote!(#v >= #l));
        }
        if thi < fhi {
            let h = lit(thi);
            checks.push(quote::quote!(#v <= #h));
        }
        let to_ident = quote::format_ident!("{}", to.name());
        let cond = if checks.is_empty() {
            quote::quote!(true)
        } else {
            quote::quote!(#(#checks)&&*)
        };
        let body: syn::Expr = match syn::parse2(quote::quote!(
            if #cond { Ok(#v as #to_ident) } else { Err(TryFromIntError(())) }
        )) {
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
        self.with_bindings(vec![(v, a, false)], &body, expected, span)
    }

    /// `f32::from(x)` / `f64::from(x)`: from the integer and float types
    /// whose every value the target holds exactly.
    pub fn float_conversion(&mut self, to: FloatTy, a: Expr, span: Span) -> Expr {
        let at = self.shallow(&a.ty);
        // An unsuffixed literal argument takes `i32`, as rustc's fallback.
        let at = if self.vars.is_int_var(&at) {
            self.vars.unify(&at, &Ty::Int(IntTy::I32));
            Ty::Int(IntTy::I32)
        } else if self.vars.is_float_var(&at) {
            self.vars.unify(&at, &Ty::Float(FloatTy::F64));
            Ty::Float(FloatTy::F64)
        } else {
            at
        };
        let wide = to == FloatTy::F64;
        let allowed = match &at {
            Ty::Error => return err_expr(span),
            Ty::Float(f) => *f == to || wide,
            Ty::Int(IntTy::I8 | IntTy::I16 | IntTy::U8 | IntTy::U16) => true,
            Ty::Int(IntTy::I32 | IntTy::U32) => wide,
            _ => false,
        };
        if !allowed {
            let shown = self.show(&at);
            self.push_diag(
                Diagnostic::error(
                    codes::NO_METHOD,
                    span,
                    format!(
                        "the trait `From<{shown}>` is not implemented for `{}`",
                        to.name()
                    ),
                )
                .help("use an `as` cast"),
            );
            return err_expr(span);
        }
        mk(ExprKind::Cast(Box::new(a)), Ty::Float(to), span)
    }

    /// `x.into()` between number types: the target's `From` conversion.
    pub fn numeric_into(&mut self, a: Expr, to: &Ty, span: Span) -> Expr {
        match to {
            Ty::Int(i) => self.int_conversion(*i, false, a, None, span),
            Ty::Float(f) => self.float_conversion(*f, a, span),
            _ => a,
        }
    }

    pub fn lang_assoc_call(
        &mut self,
        owner: Ty,
        name: &str,
        args: &[&syn::Expr],
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        match (&owner, name) {
            (Ty::Int(to), "from" | "try_from") => {
                let to = *to;
                if args.len() != 1 {
                    self.error(codes::WRONG_ARG_COUNT, span, "expected 1 argument");
                    return err_expr(span);
                }
                let a = self.expr(args[0], None);
                self.int_conversion(to, name == "try_from", a, expected, span)
            }
            (Ty::Float(to), "from") => {
                let to = *to;
                if args.len() != 1 {
                    self.error(codes::WRONG_ARG_COUNT, span, "expected 1 argument");
                    return err_expr(span);
                }
                let a = self.expr(args[0], None);
                self.float_conversion(to, a, span)
            }
            (Ty::ModelList(_, false), "new") => {
                if !args.is_empty() {
                    self.error(codes::WRONG_ARG_COUNT, span, "`new` takes no arguments");
                    return err_expr(span);
                }
                if let Some(e) = expected {
                    self.vars.unify(&owner, e);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::staged_new".into()),
                        args: Vec::new(),
                    },
                    owner,
                    span,
                )
            }
            (Ty::ModelList(_, false), "with_capacity" | "bounded") => {
                if args.len() != 1 {
                    self.error(codes::WRONG_ARG_COUNT, span, "expected 1 argument");
                    return err_expr(span);
                }
                let cap = self.expr_coerce(args[0], &Ty::usize());
                if let Some(e) = expected {
                    self.vars.unify(&owner, e);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::staged_with_capacity".into()),
                        args: vec![cap],
                    },
                    owner,
                    span,
                )
            }
            (Ty::ModelList(_, false), "from") if args.len() == 1 => {
                let a = self.expr(args[0], None);
                let elem = match self.shallow(&owner) {
                    Ty::ModelList(e, _) => *e,
                    _ => unreachable!(),
                };
                if let Some(e) = expected {
                    self.vars.unify(&owner, e);
                }
                let vec_ty = Ty::Vec(Box::new(elem.clone()));
                let vec_expr = match self.shallow(&a.ty) {
                    Ty::Array(t, _) => {
                        self.vars.unify(&t, &elem);
                        match a.kind {
                            ExprKind::Array(items) => mk(ExprKind::VecLit(items), vec_ty, span),
                            _ => mk(
                                ExprKind::Call {
                                    callee: Callee::Intrinsic("Vec::from_array".into()),
                                    args: vec![a],
                                },
                                vec_ty,
                                span,
                            ),
                        }
                    }
                    Ty::Vec(t) => {
                        self.vars.unify(&t, &elem);
                        a
                    }
                    _ => {
                        self.error(
                            codes::UNSUPPORTED_METHOD,
                            span,
                            "`ModelList::from` takes an array or `Vec`",
                        );
                        return err_expr(span);
                    }
                };
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelList::staged_from_vec".into()),
                        args: vec![vec_expr],
                    },
                    owner,
                    span,
                )
            }
            (Ty::ModelMap(_, _, false), "new" | "default") => {
                if !args.is_empty() {
                    self.error(
                        codes::WRONG_ARG_COUNT,
                        span,
                        format!("`{name}` takes no arguments"),
                    );
                    return err_expr(span);
                }
                if let Some(e) = expected {
                    self.vars.unify(&owner, e);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::staged_new".into()),
                        args: Vec::new(),
                    },
                    owner,
                    span,
                )
            }
            (Ty::ModelMap(_, _, false), "with_capacity" | "bounded") => {
                if args.len() != 1 {
                    self.error(codes::WRONG_ARG_COUNT, span, "expected 1 argument");
                    return err_expr(span);
                }
                let cap = self.expr_coerce(args[0], &Ty::usize());
                if let Some(e) = expected {
                    self.vars.unify(&owner, e);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelMap::staged_with_capacity".into()),
                        args: vec![cap],
                    },
                    owner,
                    span,
                )
            }
            (Ty::ModelSet(_, false), "new" | "default") => {
                if !args.is_empty() {
                    self.error(
                        codes::WRONG_ARG_COUNT,
                        span,
                        format!("`{name}` takes no arguments"),
                    );
                    return err_expr(span);
                }
                if let Some(e) = expected {
                    self.vars.unify(&owner, e);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::staged_new".into()),
                        args: Vec::new(),
                    },
                    owner,
                    span,
                )
            }
            (Ty::ModelSet(_, false), "with_capacity" | "bounded") => {
                if args.len() != 1 {
                    self.error(codes::WRONG_ARG_COUNT, span, "expected 1 argument");
                    return err_expr(span);
                }
                let cap = self.expr_coerce(args[0], &Ty::usize());
                if let Some(e) = expected {
                    self.vars.unify(&owner, e);
                }
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::staged_with_capacity".into()),
                        args: vec![cap],
                    },
                    owner,
                    span,
                )
            }
            (Ty::ModelSet(_, false), "from_iter") if args.len() == 1 => {
                let a = self.expr(args[0], None);
                let key = match self.shallow(&owner) {
                    Ty::ModelSet(k, _) => *k,
                    _ => unreachable!(),
                };
                if let Some(e) = expected {
                    self.vars.unify(&owner, e);
                }
                let vec_ty = Ty::Vec(Box::new(key.clone()));
                let vec_expr = match self.shallow(&a.ty) {
                    Ty::Array(t, _) => {
                        self.vars.unify(&t, &key);
                        match a.kind {
                            ExprKind::Array(items) => mk(ExprKind::VecLit(items), vec_ty, span),
                            _ => mk(
                                ExprKind::Call {
                                    callee: Callee::Intrinsic("Vec::from_array".into()),
                                    args: vec![a],
                                },
                                vec_ty,
                                span,
                            ),
                        }
                    }
                    Ty::Vec(t) => {
                        self.vars.unify(&t, &key);
                        a
                    }
                    _ => {
                        self.error(
                            codes::UNSUPPORTED_METHOD,
                            span,
                            "`ModelSet::from_iter` takes an array or `Vec`",
                        );
                        return err_expr(span);
                    }
                };
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("ModelSet::staged_from_vec".into()),
                        args: vec![vec_expr],
                    },
                    owner,
                    span,
                )
            }
            (Ty::Vec(_), "new") | (Ty::Vec(_), "with_capacity") => {
                if name == "with_capacity" {
                    if args.len() != 1 {
                        self.error(codes::WRONG_ARG_COUNT, span, "expected 1 argument");
                        return err_expr(span);
                    }
                    let _ = self.expr_coerce(args[0], &Ty::usize());
                }
                if let Some(e) = expected {
                    self.vars.unify(&owner, e);
                }
                mk(ExprKind::VecLit(Vec::new()), owner, span)
            }
            (Ty::Vec(_), "from") if args.len() == 1 => {
                let a = self.expr(args[0], None);
                let elem = match self.shallow(&owner) {
                    Ty::Vec(e) => *e,
                    _ => unreachable!(),
                };
                match self.shallow(&a.ty) {
                    Ty::Array(t, _) => {
                        self.vars.unify(&t, &elem);
                        let ExprKind::Array(items) = a.kind else {
                            return mk(
                                ExprKind::Call {
                                    callee: Callee::Intrinsic("Vec::from_array".into()),
                                    args: vec![a],
                                },
                                owner,
                                span,
                            );
                        };
                        mk(ExprKind::VecLit(items), owner, span)
                    }
                    _ => {
                        self.error(
                            codes::UNSUPPORTED_METHOD,
                            span,
                            "`Vec::from` takes an array",
                        );
                        err_expr(span)
                    }
                }
            }
            (Ty::Cow(_), "default") if args.is_empty() => {
                if let Some(e) = expected {
                    self.vars.unify(&owner, e);
                }
                let elem = match self.shallow(&owner) {
                    Ty::Cow(e) => *e,
                    _ => unreachable!(),
                };
                mk(
                    ExprKind::LangVariant {
                        variant: 1,
                        value: Some(Box::new(mk(
                            ExprKind::VecLit(Vec::new()),
                            Ty::Vec(Box::new(elem)),
                            span,
                        ))),
                    },
                    owner,
                    span,
                )
            }
            (Ty::Cow(_), "from") if args.len() == 1 => {
                let elem = match self.shallow(&owner) {
                    Ty::Cow(e) => *e,
                    _ => unreachable!(),
                };
                let a = self.expr(args[0], None);
                match self.shallow(&a.ty) {
                    Ty::Vec(t) => {
                        self.vars.unify(&t, &elem);
                        mk(
                            ExprKind::LangVariant {
                                variant: 1,
                                value: Some(Box::new(a)),
                            },
                            owner,
                            span,
                        )
                    }
                    Ty::Ref(false, inner) => {
                        let inner = self.shallow(&inner);
                        match inner {
                            Ty::Slice(t) | Ty::Array(t, _) => {
                                self.vars.unify(&t, &elem);
                                let slice_ty = Ty::Ref(false, Box::new(Ty::Slice(Box::new(elem))));
                                let v = self.coerce(a, &slice_ty);
                                mk(
                                    ExprKind::LangVariant {
                                        variant: 0,
                                        value: Some(Box::new(v)),
                                    },
                                    owner,
                                    span,
                                )
                            }
                            _ => {
                                self.error(
                                    codes::UNSUPPORTED_METHOD,
                                    span,
                                    "`Cow::from` takes a slice or `Vec`",
                                );
                                err_expr(span)
                            }
                        }
                    }
                    _ => {
                        self.error(
                            codes::UNSUPPORTED_METHOD,
                            span,
                            "`Cow::from` takes a slice or `Vec`",
                        );
                        err_expr(span)
                    }
                }
            }
            (Ty::Signal(elem), "new") if args.len() == 1 => {
                let v = self.expr_coerce(args[0], elem);
                mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("Signal::new_any".into()),
                        args: vec![v],
                    },
                    Ty::Signal(elem.clone()),
                    span,
                )
            }
            // `Option::is_some(&x)` / `Vec::len(&v)` / `Cow::as_ref(&c)` / `Signal::get(&s)`:
            // a method called by its path, the first argument its receiver.
            (Ty::Option(_) | Ty::Vec(_) | Ty::Cow(_) | Ty::Signal(_), _) if !args.is_empty() => {
                let recv = args[0];
                let rest = &args[1..];
                let method = syn::Ident::new(name, syn::spanned::Spanned::span(recv));
                let call: syn::Expr = syn::parse_quote!((#recv).#method(#(#rest),*));
                self.expr(&call, expected)
            }
            _ => {
                let shown = self.show(&owner);
                self.error(
                    codes::UNSUPPORTED_METHOD,
                    span,
                    format!("`{shown}::{name}` is not supported in dynamic modules"),
                );
                err_expr(span)
            }
        }
    }
}

/// The slice methods taking `&mut self`.
pub(crate) const MUT_SLICE_METHODS: &[&str] = &[
    "swap",
    "fill",
    "reverse",
    "rotate_left",
    "rotate_right",
    "sort",
    "sort_unstable",
    "sort_by",
    "sort_unstable_by",
    "sort_by_key",
    "sort_unstable_by_key",
    "get_mut",
    "first_mut",
    "last_mut",
    "copy_from_slice",
    "clone_from_slice",
    "copy_within",
    "iter_mut",
];

/// Whether `e` names `ident` anywhere in its tokens.
fn mentions(e: &syn::Expr, ident: &str) -> bool {
    fn go(tokens: proc_macro2::TokenStream, ident: &str) -> bool {
        tokens.into_iter().any(|t| match t {
            proc_macro2::TokenTree::Ident(i) => i == ident,
            proc_macro2::TokenTree::Group(g) => go(g.stream(), ident),
            _ => false,
        })
    }
    go(quote::quote!(#e), ident)
}
