//! `From` conversions the API catalog describes for framework types:
//! `Fixed::from(7)` and `let f: Fixed = 7.into()` pick the described
//! `impl From<S> for T` whose source `S` is the argument's type, as rustc
//! selects the impl; a numeric literal takes the one numeric source of
//! its kind, else `i32` / `f64`.

use mirui_schema::api::{CallableRef, CatalogEntry, TyRef};

use crate::diag::{Diagnostic, Span, codes};
use crate::thir::ty::ExternTy;
use crate::thir::*;

use super::expr::{FnCx, err_expr, mk};

impl FnCx<'_, '_> {
    /// The described `From` impls of `x`, as `(entry, source type)`.
    pub(crate) fn described_from(
        &mut self,
        x: &ExternTy,
        span: Span,
    ) -> Vec<(CatalogEntry<CallableRef>, Ty)> {
        let mut out = Vec::new();
        for d in self.cx.catalog.descriptions() {
            for (id, c) in d.callables() {
                let CallableRef::Method { owner, item } = c else {
                    continue;
                };
                let TyRef::Named(p) = &owner.self_ty else {
                    continue;
                };
                if owner.trait_name != Some("From")
                    || item.name != "from"
                    || item.params.len() != 1
                    || p.name != x.desc.name
                    || p.namespace != x.namespace
                {
                    continue;
                }
                let src = self.cx.ty_from_ref(&item.params[0].ty, span);
                let entry = CatalogEntry {
                    namespace: d.namespace,
                    id: Some(id),
                    item: c,
                };
                out.push((entry, src));
            }
        }
        out
    }

    /// The source type a numeric literal takes when converted into `x`.
    pub(crate) fn described_from_literal(
        &mut self,
        x: &ExternTy,
        int: bool,
        span: Span,
    ) -> Option<Ty> {
        let sources: Vec<Ty> = self
            .described_from(x, span)
            .into_iter()
            .map(|(_, s)| s)
            .filter(|s| {
                if int {
                    s.is_integer()
                } else {
                    matches!(s, Ty::Float(_))
                }
            })
            .collect();
        match sources.as_slice() {
            [one] => Some(one.clone()),
            _ => None,
        }
    }

    /// `T::from(arg)` on a described type with `From` impls; `None` when
    /// the call is not one.
    pub(crate) fn described_from_call(
        &mut self,
        owner: &Ty,
        item: &CallableRef,
        args: &[&syn::Expr],
        span: Span,
    ) -> Option<Expr> {
        let (Ty::Extern(x), CallableRef::Method { owner: o, item: f }, [arg]) = (owner, item, args)
        else {
            return None;
        };
        if o.trait_name != Some("From") || f.name != "from" {
            return None;
        }
        let value = self.expr(arg, None);
        Some(self.described_into(value, x, span))
    }

    /// An argument for an `impl Into<T>` parameter: a `T` as it is, anything
    /// else through the `From` impls of `T` the catalog describes.
    pub(crate) fn native_into_arg(&mut self, a: &syn::Expr, target: &TyRef, span: Span) -> Expr {
        let t = self.cx.ty_from_ref(target, span);
        if t == Ty::String {
            if let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(text),
                ..
            }) = a
            {
                // `impl Into<String>` and `impl Into<Cow<'static, str>>` take a
                // string literal as rustc does; it crosses as module text.
                return mk(ExprKind::Lit(Lit::Str(text.value())), Ty::String, span);
            }
            let value = self.expr(a, None);
            if matches!(self.shallow(&value.ty), Ty::Ref(false, ref inner) if matches!(**inner, Ty::Str))
            {
                let sp = value.span;
                return mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("String::from".into()),
                        args: vec![value],
                    },
                    Ty::String,
                    sp,
                );
            }
            return self.coerce(value, &t);
        }
        if let Ty::Option(inner) = &t
            && let Ty::Extern(x) = **inner
        {
            let value = self.expr(a, None);
            let vt = self.shallow(&value.ty);
            if matches!(vt, Ty::Option(_) | Ty::Error) || vt == t {
                return self.coerce(value, &t);
            }
            let numeric = self.vars.is_int_var(&vt) || self.vars.is_float_var(&vt);
            let inner_val = if !numeric && (vt == **inner || matches!(vt, Ty::Infer(_))) {
                self.coerce(value, inner)
            } else {
                self.described_into(value, &x, span)
            };
            let v = self.fresh_ident("some");
            let body: syn::Expr = syn::parse_quote!(Some(#v));
            return self.with_bindings(vec![(v, inner_val, false)], &body, Some(&t), span);
        }
        let Ty::Extern(x) = &t else {
            return self.expr_coerce(a, &t);
        };
        let x = *x;
        let value = self.expr(a, None);
        let vt = self.shallow(&value.ty);
        let numeric = self.vars.is_int_var(&vt) || self.vars.is_float_var(&vt);
        if !numeric && (vt == t || matches!(vt, Ty::Infer(_)) || vt.contains_error()) {
            return self.coerce(value, &t);
        }
        self.described_into(value, &x, span)
    }

    /// An argument of an `impl IntoIterator<Item = T>` parameter: an array
    /// or a `Vec` of `T`, moved into a temporary and passed as a slice of
    /// it, which the callee collects.
    pub(crate) fn native_into_iter_arg(&mut self, a: &syn::Expr, elem: Ty, span: Span) -> Expr {
        let value = self.expr(a, None);
        let vt = self.shallow(&value.ty);
        if vt.contains_error() {
            return value;
        }
        let ok = match &vt {
            Ty::Array(t, _) | Ty::Vec(t) => self.vars.unify(t, &elem),
            _ => false,
        };
        if !ok {
            let (want, got) = (self.show(&elem), self.show(&vt));
            self.error(
                codes::TYPE_MISMATCH,
                span,
                format!("expected an array or a `Vec` of `{want}`, found `{got}`"),
            );
            return err_expr(span);
        }
        // `{ let tmp = value; &tmp[..] }`: the value moves into the call.
        let tmp = self.new_local("<elements>", vt.clone(), false, span);
        let bind = Pat {
            kind: PatKind::Binding {
                local: tmp,
                by_ref: None,
                sub: None,
            },
            ty: vt.clone(),
            span,
        };
        let local = mk(ExprKind::Local(tmp), vt, span);
        let borrowed = self.autoref(local, false);
        let slice = Ty::Ref(false, Box::new(Ty::Slice(Box::new(elem))));
        let tail = self.coerce(borrowed, &slice);
        mk(
            ExprKind::Block(Block {
                stmts: vec![Stmt::Let {
                    pat: bind,
                    init: Some(value),
                    otherwise: None,
                }],
                tail: Some(Box::new(tail)),
            }),
            slice,
            span,
        )
    }

    /// Convert `value` into the described type `x` through its `From` impls.
    pub(crate) fn described_into(&mut self, value: Expr, x: &ExternTy, span: Span) -> Expr {
        let impls = self.described_from(x, span);
        let mut t = self.shallow(&value.ty);
        if self.vars.is_int_var(&t) || self.vars.is_float_var(&t) {
            let int = self.vars.is_int_var(&t);
            let pick = self.described_from_literal(x, int, span).unwrap_or(if int {
                Ty::Int(crate::resolve_names::IntTy::I32)
            } else {
                Ty::Float(crate::resolve_names::FloatTy::F64)
            });
            self.vars.unify(&t, &pick);
            t = pick;
        }
        let mut unresolved = false;
        let t = self.vars.resolve(&t, &mut unresolved);
        if t == Ty::Extern(*x) {
            // `impl<T> From<T> for T`.
            return value;
        }
        if x.desc.name == "ListItems" && matches!(t, Ty::ModelList(_, true)) {
            return mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic("ModelList::items".into()),
                    args: vec![value],
                },
                Ty::Extern(*x),
                span,
            );
        }
        if x.desc.name == "ListItems" && matches!(t, Ty::ModelMap(_, _, true)) {
            return mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic("ModelMap::items".into()),
                    args: vec![value],
                },
                Ty::Extern(*x),
                span,
            );
        }
        let found = impls.into_iter().find(|(_, src)| {
            *src == t || matches!((src, &t), (Ty::Ref(false, a), Ty::Ref(_, b)) if a == b)
        });
        let Some((entry, src)) = found else {
            if !t.contains_error() && !unresolved {
                let d = Diagnostic::error(
                    codes::TRAIT_BOUND,
                    span,
                    format!(
                        "the trait bound `{}: From<{}>` is not satisfied",
                        x.desc.name,
                        self.show(&t)
                    ),
                )
                .note("the API catalog describes no such `From` impl");
                self.push_diag(d);
            }
            return err_expr(span);
        };
        let value = self.coerce(value, &src);
        let ret = match entry.item {
            CallableRef::Method { item, .. } => self.cx.ty_from_ref(&item.ret, span),
            _ => Ty::Extern(*x),
        };
        mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace: entry.namespace,
                    id: entry.id.unwrap_or(0),
                    item: entry.item,
                },
                args: vec![value],
            },
            ret,
            span,
        )
    }
}
