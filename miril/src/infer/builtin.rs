//! Built-in methods of language types (`Option`, `Result`, `Vec`, arrays,
//! slices) and built-in macros. Closure-taking methods are expanded inline.

use proc_macro2::{Span as PSpan, TokenStream};
use quote::quote_spanned;
use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::punctuated::Punctuated;

use super::expr::{FnCx, err_expr, mk, unit};
use crate::diag::{Diagnostic, Span, codes};
use crate::thir::*;

/// Inline a closure (or function path) applied to argument expressions.
pub(crate) fn inline_call(
    f: &syn::Expr,
    inputs: &[TokenStream],
    sp: PSpan,
) -> Result<syn::Expr, &'static str> {
    match f {
        syn::Expr::Closure(c) => {
            if c.inputs.len() != inputs.len() {
                return Err("closure takes the wrong number of parameters");
            }
            if c.asyncness.is_some() || c.capture.is_some() && false {
                return Err("unsupported closure");
            }
            let mut body = (*c.body).clone();
            let label = syn::Lifetime::new("'__mir_closure", sp);
            let has_return = rewrite_returns(&mut body, &label);
            // `x?` leaves the closure, not the function around it.
            let has_return = rewrite_tries(&mut body, &label) || has_return;
            let lets = c
                .inputs
                .iter()
                .zip(inputs.iter())
                .map(|(p, v)| quote_spanned!(sp=> let #p = #v;));
            let ret_ty = match &c.output {
                syn::ReturnType::Default => None,
                syn::ReturnType::Type(_, t) => Some(t),
            };
            let inner = match ret_ty {
                Some(t) => quote_spanned!(sp=> { let __mir_ret: #t = #body; __mir_ret }),
                None => quote_spanned!(sp=> #body),
            };
            let tokens = if has_return {
                quote_spanned!(sp=> { #(#lets)* #label: { #inner } })
            } else {
                quote_spanned!(sp=> { #(#lets)* #inner })
            };
            syn::parse2(tokens).map_err(|_| "closure expansion failed")
        }
        syn::Expr::Path(_) => {
            let tokens = quote_spanned!(sp=> #f(#(#inputs),*));
            syn::parse2(tokens).map_err(|_| "call expansion failed")
        }
        _ => Err("expected a closure or a function name"),
    }
}

/// Replace `x?` (outside nested closures) by `__mir_try!('label, x)`,
/// which breaks out of the block `'label` with the `None` or `Err`.
fn rewrite_tries(e: &mut syn::Expr, label: &syn::Lifetime) -> bool {
    struct V<'a>(&'a syn::Lifetime, bool);
    impl syn::visit_mut::VisitMut for V<'_> {
        fn visit_expr_mut(&mut self, e: &mut syn::Expr) {
            if matches!(e, syn::Expr::Closure(_)) {
                return;
            }
            syn::visit_mut::visit_expr_mut(self, e);
            if let syn::Expr::Try(t) = e {
                let (label, inner) = (self.0, &t.expr);
                let sp = t.question_token.span;
                *e = syn::parse_quote_spanned!(sp=> __mir_try!(#label, #inner));
                self.1 = true;
            }
        }
    }
    let mut v = V(label, false);
    syn::visit_mut::VisitMut::visit_expr_mut(&mut v, e);
    v.1
}

/// Replace `return x` (outside nested closures) by `break 'label x`.
fn rewrite_returns(e: &mut syn::Expr, label: &syn::Lifetime) -> bool {
    struct V<'a>(&'a syn::Lifetime, bool);
    impl syn::visit_mut::VisitMut for V<'_> {
        fn visit_expr_mut(&mut self, e: &mut syn::Expr) {
            if let syn::Expr::Return(r) = e {
                let label = self.0.clone();
                let value = r.expr.take();
                *e = syn::Expr::Break(syn::ExprBreak {
                    attrs: Vec::new(),
                    break_token: Default::default(),
                    label: Some(label),
                    expr: value,
                });
                self.1 = true;
                if let syn::Expr::Break(b) = e
                    && let Some(v) = &mut b.expr
                {
                    self.visit_expr_mut(v);
                }
                return;
            }
            if matches!(e, syn::Expr::Closure(_)) {
                return;
            }
            syn::visit_mut::visit_expr_mut(self, e);
        }
    }
    let mut v = V(label, false);
    syn::visit_mut::VisitMut::visit_expr_mut(&mut v, e);
    v.1
}

impl FnCx<'_, '_> {
    /// Lower generated syntax inside a scope where `bindings` are bound to
    /// already-lowered values.
    pub fn with_bindings(
        &mut self,
        bindings: Vec<(proc_macro2::Ident, Expr, bool)>,
        body: &syn::Expr,
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        self.scopes.push(Vec::new());
        let mut stmts = Vec::new();
        for (name, value, mutable) in bindings {
            let (s, _) = self.temp_stmt(&name, value, mutable);
            stmts.push(s);
        }
        let v = self.expr(body, expected);
        self.scopes.pop();
        let ty = v.ty.clone();
        mk(
            ExprKind::Block(Block {
                stmts,
                tail: Some(Box::new(v)),
            }),
            ty,
            span,
        )
    }

    pub(super) fn closure_arg_error(&mut self, span: Span, msg: &str) -> Expr {
        self.error(codes::ESCAPING_CLOSURE, span, msg.to_string());
        err_expr(span)
    }

    /// Methods of `Option`, `Result`, `Vec`, arrays and slices.
    #[allow(clippy::too_many_arguments)]
    pub fn lang_method(
        &mut self,
        recv: Expr,
        t: &Ty,
        name: &str,
        args: &[&syn::Expr],
        _turbofish: Option<&[Ty]>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Option<Expr> {
        let sp = PSpan::call_site();
        let a = |i: usize| -> Option<&syn::Expr> { args.get(i).copied() };
        let tmp = self.fresh_ident("recv");
        let v = quote::quote!(#tmp);
        macro_rules! expand {
            ($recv:expr, $mutable:expr, $($tt:tt)*) => {{
                let body: syn::Expr = match syn::parse2(quote_spanned!(sp=> $($tt)*)) {
                    Ok(b) => b,
                    Err(e) => {
                        self.error(codes::UNSUPPORTED_EXPR, span, format!("internal expansion error: {e}"));
                        return Some(err_expr(span));
                    }
                };
                return Some(self.with_bindings(vec![(tmp.clone(), $recv, $mutable)], &body, expected, span));
            }};
        }
        macro_rules! closure {
            ($f:expr, [$($input:expr),*]) => {{
                let Some(f) = $f else {
                    return Some(self.closure_arg_error(span, "missing closure argument"));
                };
                match inline_call(f, &[$($input),*], sp) {
                    Ok(e) => e,
                    Err(msg) => return Some(self.closure_arg_error(span, msg)),
                }
            }};
        }
        let n_args = args.len();
        let want = |n: usize, cx: &mut Self| -> bool {
            if n_args != n {
                cx.error(
                    codes::WRONG_ARG_COUNT,
                    span,
                    format!("`{name}` takes {n} argument(s) but {n_args} were supplied"),
                );
                false
            } else {
                true
            }
        };
        match t {
            Ty::Option(inner) => {
                let x = quote::quote!(__mir_x);
                match name {
                    "is_some" if want(0, self) => {
                        expand!(recv, false, match #v { Some(_) => true, None => false })
                    }
                    "is_none" if want(0, self) => {
                        expand!(recv, false, match #v { Some(_) => false, None => true })
                    }
                    "unwrap" if want(0, self) => {
                        expand!(recv, false, match #v { Some(x) => x, None => __mir_trap!(2, "called `Option::unwrap()` on a `None` value") })
                    }
                    "expect" if want(1, self) => {
                        let m = a(0)?;
                        expand!(recv, false, match #v { Some(x) => x, None => __mir_trap!(2, #m) })
                    }
                    "unwrap_or" if want(1, self) => {
                        let d = a(0)?;
                        expand!(recv, false, match #v { Some(x) => x, None => #d })
                    }
                    "unwrap_or_default" if want(0, self) => {
                        expand!(recv, false, match #v { Some(x) => x, None => Default::default() })
                    }
                    "unwrap_or_else" if want(1, self) => {
                        let f = closure!(a(0), []);
                        expand!(recv, false, match #v { Some(x) => x, None => #f })
                    }
                    "map" if want(1, self) => {
                        let f = closure!(a(0), [x.clone()]);
                        expand!(recv, false, match #v { Some(#x) => Some(#f), None => None })
                    }
                    "and_then" if want(1, self) => {
                        let f = closure!(a(0), [x.clone()]);
                        expand!(recv, false, match #v { Some(#x) => #f, None => None })
                    }
                    // `Option<Option<T>>` only, as rustc.
                    "flatten" if want(0, self) => {
                        let Ty::Option(inner) = t else { unreachable!() };
                        let it = self.shallow(inner);
                        let numeric = self.vars.is_int_var(&it) || self.vars.is_float_var(&it);
                        if numeric || !matches!(it, Ty::Option(_) | Ty::Infer(_)) {
                            let shown = self.show(t);
                            self.error(
                                codes::NO_METHOD,
                                span,
                                format!("no method named `flatten` found for `{shown}`"),
                            );
                            return Some(err_expr(span));
                        }
                        expand!(recv, false, match #v { Some(x) => x, None => None })
                    }
                    "map_or" if want(2, self) => {
                        let d = a(0)?;
                        let f = closure!(a(1), [x.clone()]);
                        expand!(recv, false, match #v { Some(#x) => #f, None => #d })
                    }
                    "map_or_else" if want(2, self) => {
                        let d = closure!(a(0), []);
                        let f = closure!(a(1), [x.clone()]);
                        expand!(recv, false, match #v { Some(#x) => #f, None => #d })
                    }
                    "is_some_and" if want(1, self) => {
                        let f = closure!(a(0), [x.clone()]);
                        expand!(recv, false, match #v { Some(#x) => #f, None => false })
                    }
                    "is_none_or" if want(1, self) => {
                        let f = closure!(a(0), [x.clone()]);
                        expand!(recv, false, match #v { Some(#x) => #f, None => true })
                    }
                    "filter" if want(1, self) => {
                        let f = closure!(a(0), [quote::quote!(&#x)]);
                        expand!(recv, false, match #v { Some(#x) => if #f { Some(#x) } else { None }, None => None })
                    }
                    "or" if want(1, self) => {
                        let o = a(0)?;
                        expand!(recv, false, match #v { Some(x) => Some(x), None => #o })
                    }
                    "or_else" if want(1, self) => {
                        let f = closure!(a(0), []);
                        expand!(recv, false, match #v { Some(x) => Some(x), None => #f })
                    }
                    "xor" if want(1, self) => {
                        let o = a(0)?;
                        expand!(recv, false, match (#v, #o) { (Some(x), None) => Some(x), (None, Some(y)) => Some(y), _ => None })
                    }
                    "ok_or" if want(1, self) => {
                        let e = a(0)?;
                        expand!(recv, false, match #v { Some(x) => Ok(x), None => Err(#e) })
                    }
                    "ok_or_else" if want(1, self) => {
                        let f = closure!(a(0), []);
                        expand!(recv, false, match #v { Some(x) => Ok(x), None => Err(#f) })
                    }
                    "zip" if want(1, self) => {
                        let o = a(0)?;
                        expand!(recv, false, match (#v, #o) { (Some(x), Some(y)) => Some((x, y)), _ => None })
                    }
                    "clone" if want(0, self) => {
                        let r = self.reborrow(recv, false);
                        expand!(r, false, match #v { Some(x) => Some(x.clone()), None => None })
                    }
                    "copied" if want(0, self) => {
                        expand!(recv, false, match #v { Some(x) => Some(*x), None => None })
                    }
                    "cloned" if want(0, self) => {
                        expand!(recv, false, match #v { Some(x) => Some(x.clone()), None => None })
                    }
                    "as_ref" if want(0, self) => {
                        let r = self.autoref(recv, false);
                        expand!(r, false, match #v { Some(x) => Some(x), None => None })
                    }
                    "as_mut" if want(0, self) => {
                        let r = self.autoref(recv, true);
                        expand!(r, false, match #v { Some(x) => Some(x), None => None })
                    }
                    "as_deref" if want(0, self) => {
                        let r = self.autoref(recv, false);
                        match self.shallow(inner) {
                            Ty::String => {
                                expand!(r, false, match #v { Some(x) => Some(x.as_str()), None => None })
                            }
                            Ty::Vec(_) => {
                                expand!(r, false, match #v { Some(x) => Some(&x[..]), None => None })
                            }
                            Ty::Cow(_) => {
                                expand!(r, false, match #v { Some(x) => Some(x.as_ref()), None => None })
                            }
                            Ty::Ref(false, _) => {
                                expand!(r, false, match #v { Some(x) => Some(*x), None => None })
                            }
                            Ty::Ref(true, target) => match self.shallow(&target) {
                                Ty::Str | Ty::Slice(_) => {
                                    expand!(r, false, match #v { Some(x) => Some(&**x), None => None })
                                }
                                _ => {
                                    expand!(r, false, match #v { Some(x) => Some(&**x), None => None })
                                }
                            },
                            _ => None,
                        }
                    }
                    "as_deref_mut" if want(0, self) => {
                        let r = self.autoref(recv, true);
                        match self.shallow(inner) {
                            Ty::Vec(_) => {
                                expand!(r, false, match #v { Some(x) => Some(&mut x[..]), None => None })
                            }
                            Ty::Ref(true, _) => {
                                expand!(r, false, match #v { Some(x) => Some(&mut **x), None => None })
                            }
                            _ => None,
                        }
                    }
                    "take" if want(0, self) => {
                        let r = self.autoref(recv, true);
                        expand!(r, false, { let old = *#v; *#v = None; old })
                    }
                    "replace" if want(1, self) => {
                        let r = self.autoref(recv, true);
                        let n = a(0)?;
                        expand!(r, false, { let old = *#v; *#v = Some(#n); old })
                    }
                    "insert" if want(1, self) => {
                        let r = self.autoref(recv, true);
                        let n = a(0)?;
                        expand!(r, false, { *#v = Some(#n); match #v { Some(x) => x, None => __mir_trap!(5) } })
                    }
                    "get_or_insert" if want(1, self) => {
                        let r = self.autoref(recv, true);
                        let n = a(0)?;
                        expand!(r, false, { if let None = *#v { *#v = Some(#n); } match #v { Some(x) => x, None => __mir_trap!(5) } })
                    }
                    "get_or_insert_with" if want(1, self) => {
                        let r = self.autoref(recv, true);
                        let f = closure!(a(0), []);
                        expand!(r, false, { if let None = *#v { *#v = Some(#f); } match #v { Some(x) => x, None => __mir_trap!(5) } })
                    }
                    "unwrap_unchecked" | "iter" | "iter_mut" | "into_iter" => None,
                    _ => None,
                }
            }
            Ty::Result(ok, _) => {
                let x = quote::quote!(__mir_x);
                match name {
                    "is_ok" if want(0, self) => {
                        expand!(recv, false, match #v { Ok(_) => true, Err(_) => false })
                    }
                    "is_err" if want(0, self) => {
                        expand!(recv, false, match #v { Ok(_) => false, Err(_) => true })
                    }
                    "unwrap" if want(0, self) => {
                        expand!(recv, false, match #v { Ok(x) => x, Err(__mir_e) => __mir_trap!(3, format!("called `Result::unwrap()` on an `Err` value: {:?}", __mir_e)) })
                    }
                    "expect" if want(1, self) => {
                        let m = a(0)?;
                        expand!(recv, false, match #v { Ok(x) => x, Err(__mir_e) => __mir_trap!(3, format!("{}: {:?}", #m, __mir_e)) })
                    }
                    "unwrap_err" if want(0, self) => {
                        expand!(recv, false, match #v { Err(e) => e, Ok(__mir_o) => __mir_trap!(3, format!("called `Result::unwrap_err()` on an `Ok` value: {:?}", __mir_o)) })
                    }
                    "expect_err" if want(1, self) => {
                        let m = a(0)?;
                        expand!(recv, false, match #v { Err(e) => e, Ok(__mir_o) => __mir_trap!(3, format!("{}: {:?}", #m, __mir_o)) })
                    }
                    "unwrap_or" if want(1, self) => {
                        let d = a(0)?;
                        expand!(recv, false, match #v { Ok(x) => x, Err(_) => #d })
                    }
                    "unwrap_or_default" if want(0, self) => {
                        expand!(recv, false, match #v { Ok(x) => x, Err(_) => Default::default() })
                    }
                    "unwrap_or_else" if want(1, self) => {
                        let f = closure!(a(0), [x.clone()]);
                        expand!(recv, false, match #v { Ok(x) => x, Err(#x) => #f })
                    }
                    "ok" if want(0, self) => {
                        expand!(recv, false, match #v { Ok(x) => Some(x), Err(_) => None })
                    }
                    "err" if want(0, self) => {
                        expand!(recv, false, match #v { Ok(_) => None, Err(e) => Some(e) })
                    }
                    "map" if want(1, self) => {
                        let f = closure!(a(0), [x.clone()]);
                        expand!(recv, false, match #v { Ok(#x) => Ok(#f), Err(e) => Err(e) })
                    }
                    "map_err" if want(1, self) => {
                        let f = closure!(a(0), [x.clone()]);
                        expand!(recv, false, match #v { Ok(o) => Ok(o), Err(#x) => Err(#f) })
                    }
                    "and_then" if want(1, self) => {
                        let f = closure!(a(0), [x.clone()]);
                        expand!(recv, false, match #v { Ok(#x) => #f, Err(e) => Err(e) })
                    }
                    "or_else" if want(1, self) => {
                        let f = closure!(a(0), [x.clone()]);
                        expand!(recv, false, match #v { Ok(o) => Ok(o), Err(#x) => #f })
                    }
                    "map_or" if want(2, self) => {
                        let d = a(0)?;
                        let f = closure!(a(1), [x.clone()]);
                        expand!(recv, false, match #v { Ok(#x) => #f, Err(_) => #d })
                    }
                    "is_ok_and" if want(1, self) => {
                        let f = closure!(a(0), [x.clone()]);
                        expand!(recv, false, match #v { Ok(#x) => #f, Err(_) => false })
                    }
                    "is_err_and" if want(1, self) => {
                        let f = closure!(a(0), [x.clone()]);
                        expand!(recv, false, match #v { Err(#x) => #f, Ok(_) => false })
                    }
                    "as_ref" if want(0, self) => {
                        let r = self.autoref(recv, false);
                        expand!(r, false, match #v { Ok(x) => Ok(x), Err(e) => Err(e) })
                    }
                    "as_mut" if want(0, self) => {
                        let r = self.autoref(recv, true);
                        expand!(r, false, match #v { Ok(x) => Ok(x), Err(e) => Err(e) })
                    }
                    "as_deref" if want(0, self) => {
                        let r = self.autoref(recv, false);
                        match self.shallow(ok) {
                            Ty::String => {
                                expand!(r, false, match #v { Ok(x) => Ok(x.as_str()), Err(e) => Err(e) })
                            }
                            Ty::Vec(_) => {
                                expand!(r, false, match #v { Ok(x) => Ok(&x[..]), Err(e) => Err(e) })
                            }
                            Ty::Cow(_) => {
                                expand!(r, false, match #v { Ok(x) => Ok(x.as_ref()), Err(e) => Err(e) })
                            }
                            Ty::Ref(false, _) => {
                                expand!(r, false, match #v { Ok(x) => Ok(*x), Err(e) => Err(e) })
                            }
                            Ty::Ref(true, _) => {
                                expand!(r, false, match #v { Ok(x) => Ok(&**x), Err(e) => Err(e) })
                            }
                            _ => None,
                        }
                    }
                    "as_deref_mut" if want(0, self) => {
                        let r = self.autoref(recv, true);
                        match self.shallow(ok) {
                            Ty::Vec(_) => {
                                expand!(r, false, match #v { Ok(x) => Ok(&mut x[..]), Err(e) => Err(e) })
                            }
                            Ty::Ref(true, _) => {
                                expand!(r, false, match #v { Ok(x) => Ok(&mut **x), Err(e) => Err(e) })
                            }
                            _ => None,
                        }
                    }
                    "clone" if want(0, self) => {
                        let r = self.reborrow(recv, false);
                        expand!(r, false, match #v { Ok(x) => Ok(x.clone()), Err(e) => Err(e.clone()) })
                    }
                    "copied" if want(0, self) => {
                        expand!(recv, false, match #v { Ok(x) => Ok(*x), Err(e) => Err(e) })
                    }
                    "cloned" if want(0, self) => {
                        expand!(recv, false, match #v { Ok(x) => Ok(x.clone()), Err(e) => Err(e) })
                    }
                    _ => None,
                }
            }
            Ty::Vec(_) | Ty::Array(..) | Ty::Slice(_) => {
                self.seq_method(recv, t, name, args, expected, span)
            }
            Ty::Cow(elem) => {
                let elem = (**elem).clone();
                match name {
                    "as_ref" | "deref" if want(0, self) => {
                        let r = self.autoref(recv, false);
                        Some(self.cow_as_slice(r, elem, span))
                    }
                    "clone" if want(0, self) => {
                        let r = self.autoref(recv, false);
                        Some(self.cow_clone(r, elem, span))
                    }
                    "into_owned" if want(0, self) => {
                        let recv = match self.shallow(&recv.ty) {
                            Ty::Ref(..) => {
                                let r = self.autoref(recv, false);
                                self.cow_clone(r, elem.clone(), span)
                            }
                            _ => recv,
                        };
                        expand!(
                            recv,
                            false,
                            match #v {
                                ::std::borrow::Cow::Borrowed(s) => s.to_vec(),
                                ::std::borrow::Cow::Owned(v) => v,
                            }
                        )
                    }
                    _ => {
                        let r = self.autoref(recv, false);
                        let slice = self.cow_as_slice(r, elem.clone(), span);
                        self.seq_method(
                            slice,
                            &Ty::Slice(Box::new(elem)),
                            name,
                            args,
                            expected,
                            span,
                        )
                    }
                }
            }
            Ty::Str => match name {
                "parse" if want(0, self) => {
                    let target = match _turbofish {
                        Some([t]) => Some(self.shallow(t)),
                        _ => expected.map(|e| self.shallow(e)).and_then(|e| match e {
                            Ty::Result(t, _) => Some(self.shallow(&t)),
                            _ => None,
                        }),
                    };
                    let s = self.as_str_ref(recv);
                    let s_tmp = self.fresh_ident("text");
                    let p_tmp = self.fresh_ident("parsed");
                    let (intrinsic, inner) = match &target {
                        Some(Ty::Float(FloatTy::F32)) => {
                            ("str::parse_f32", Ty::Float(FloatTy::F32))
                        }
                        Some(Ty::Int(
                            IntTy::I8 | IntTy::I16 | IntTy::I32 | IntTy::U8 | IntTy::U16,
                        )) => ("str::parse_i32", Ty::Int(IntTy::I32)),
                        Some(Ty::Infer(_)) | None => {
                            self.error(
                                codes::TYPE_ANNOTATIONS_NEEDED,
                                span,
                                "type annotations needed: write `parse::<i32>()`",
                            );
                            return Some(err_expr(span));
                        }
                        Some(other) => {
                            let shown = self.show(other);
                            self.error(
                                codes::NO_METHOD,
                                span,
                                format!(
                                    "`parse::<{shown}>()` is not supported in dynamic modules; \
                                     parse as `i32` or `f32` and convert"
                                ),
                            );
                            return Some(err_expr(span));
                        }
                    };
                    let call = mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic(intrinsic.into()),
                            args: vec![mk(ExprKind::Local(LocalId(0)), Ty::Error, span)],
                        },
                        Ty::Option(Box::new(inner)),
                        span,
                    );
                    let body = match target.as_ref() {
                        Some(Ty::Int(i)) => {
                            let ty = quote::format_ident!("{}", i.name());
                            let signed = i.signed();
                            quote_spanned!(sp=> match #p_tmp {
                                Some(x) if (#ty::MIN as i32) <= x
                                    && x <= (#ty::MAX as i32)
                                    && (#signed || !#s_tmp.starts_with("-")) => Ok(x as #ty),
                                _ => Err(__parse_int_error(#s_tmp, #signed)),
                            })
                        }
                        _ => quote_spanned!(sp=> match #p_tmp {
                            Some(x) => Ok(x),
                            None => Err(__parse_float_error(#s_tmp)),
                        }),
                    };
                    let body: syn::Expr = match syn::parse2(body) {
                        Ok(b) => b,
                        Err(e) => {
                            self.error(
                                codes::UNSUPPORTED_EXPR,
                                span,
                                format!("internal expansion error: {e}"),
                            );
                            return Some(err_expr(span));
                        }
                    };
                    // The intrinsic reads the bound text.
                    self.scopes.push(Vec::new());
                    let s_ty = s.ty.clone();
                    let (bind_s, s_local) = self.temp_stmt(&s_tmp, s, false);
                    let s_local = mk(ExprKind::Local(s_local), s_ty, span);
                    let mut call = call;
                    if let ExprKind::Call { args, .. } = &mut call.kind {
                        args[0] = s_local;
                    }
                    let (bind_p, _) = self.temp_stmt(&p_tmp, call, false);
                    let v = self.expr(&body, expected);
                    self.scopes.pop();
                    let ty = v.ty.clone();
                    Some(mk(
                        ExprKind::Block(Block {
                            stmts: vec![bind_s, bind_p],
                            tail: Some(Box::new(v)),
                        }),
                        ty,
                        span,
                    ))
                }
                "as_bytes" if want(0, self) => Some(mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("str::as_bytes".into()),
                        args: vec![self.as_str_ref(recv)],
                    },
                    Ty::Ref(false, Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8))))),
                    span,
                )),
                _ => None,
            },
            Ty::Bool => match name {
                "then" if want(1, self) => {
                    let f = closure!(a(0), []);
                    expand!(recv, false, if #v { Some(#f) } else { None })
                }
                "then_some" if want(1, self) => {
                    let x = a(0)?;
                    expand!(recv, false, { let __mir_x = #x; if #v { Some(__mir_x) } else { None } })
                }
                _ => None,
            },
            Ty::Range(_, inclusive) => {
                let inclusive = *inclusive;
                match name {
                    "contains" if want(1, self) => {
                        let x = a(0)?;
                        if inclusive {
                            expand!(recv, false, { let __mir_x = *(#x); #v.__lo <= __mir_x && __mir_x <= #v.__hi })
                        } else {
                            expand!(recv, false, { let __mir_x = *(#x); #v.__lo <= __mir_x && __mir_x < #v.__hi })
                        }
                    }
                    "is_empty" if want(0, self) => {
                        if inclusive {
                            expand!(recv, false, !(#v.__lo <= #v.__hi))
                        } else {
                            expand!(recv, false, !(#v.__lo < #v.__hi))
                        }
                    }
                    _ => {
                        // `RangeInclusive::start()` / `end()`.
                        let bound = range_bound(name)?;
                        if !inclusive || !want(0, self) {
                            return None;
                        }
                        let f = quote::format_ident!("{bound}");
                        expand!(recv, false, #v.#f)
                    }
                }
            }
            _ => None,
        }
    }

    /// Methods shared by arrays, slices and `Vec`.
    fn seq_method(
        &mut self,
        recv: Expr,
        t: &Ty,
        name: &str,
        args: &[&syn::Expr],
        expected: Option<&Ty>,
        span: Span,
    ) -> Option<Expr> {
        let sp = PSpan::call_site();
        let tmp = self.fresh_ident("seq");
        let v = quote::quote!(#tmp);
        let is_vec = matches!(t, Ty::Vec(_));
        let elem = match t {
            Ty::Vec(e) | Ty::Array(e, _) | Ty::Slice(e) => (**e).clone(),
            _ => return None,
        };
        macro_rules! expand {
            ($recv:expr, $($tt:tt)*) => {{
                let body: syn::Expr = match syn::parse2(quote_spanned!(sp=> $($tt)*)) {
                    Ok(b) => b,
                    Err(e) => {
                        self.error(codes::UNSUPPORTED_EXPR, span, format!("internal expansion error: {e}"));
                        return Some(err_expr(span));
                    }
                };
                return Some(self.with_bindings(vec![(tmp.clone(), $recv, false)], &body, expected, span));
            }};
        }
        let intrinsic = |cx: &mut Self,
                         name: &str,
                         mut lowered: Vec<Expr>,
                         ret: Ty,
                         args: &[&syn::Expr],
                         arg_tys: &[Ty]|
         -> Expr {
            if args.len() != arg_tys.len() {
                cx.error(
                    codes::WRONG_ARG_COUNT,
                    span,
                    format!("`{name}` takes {} argument(s)", arg_tys.len()),
                );
                return err_expr(span);
            }
            for (a, t) in args.iter().zip(arg_tys) {
                lowered.push(cx.expr_coerce(a, t));
            }
            mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic(format!("Vec::{name}")),
                    args: lowered,
                },
                ret,
                span,
            )
        };
        let a = |i: usize| args.get(i).copied();
        match name {
            "map" if matches!(t, Ty::Array(_, _)) && args.len() == 1 => {
                let Ty::Array(_, n) = t else { unreachable!() };
                let f = a(0)?;
                let arr = self.fresh_ident("arr");
                let mut elems = Vec::with_capacity(*n as usize);
                for i in 0..*n as usize {
                    match inline_call(f, &[quote_spanned!(sp=> #arr[#i])], sp) {
                        Ok(e) => elems.push(e),
                        Err(m) => return Some(self.closure_arg_error(span, m)),
                    }
                }
                let body: syn::Expr = syn::parse_quote_spanned!(sp=> [#(#elems),*]);
                Some(self.with_bindings(vec![(arr, recv, false)], &body, expected, span))
            }
            "len" if args.is_empty() => Some(mk(ExprKind::Len(Box::new(recv)), Ty::usize(), span)),
            "is_empty" if args.is_empty() => {
                let len = mk(ExprKind::Len(Box::new(recv)), Ty::usize(), span);
                let zero = mk(ExprKind::Lit(Lit::Int(0)), Ty::usize(), span);
                Some(mk(
                    ExprKind::Binary(BinOp::Eq, Box::new(len), Box::new(zero)),
                    Ty::Bool,
                    span,
                ))
            }
            "push" if is_vec => {
                let r = self.autoref(recv, true);
                Some(intrinsic(self, "push", vec![r], Ty::Unit, args, &[elem]))
            }
            "pop" if is_vec => {
                let r = self.autoref(recv, true);
                Some(intrinsic(
                    self,
                    "pop",
                    vec![r],
                    Ty::Option(Box::new(elem)),
                    args,
                    &[],
                ))
            }
            "clear" if is_vec => {
                let r = self.autoref(recv, true);
                Some(intrinsic(self, "clear", vec![r], Ty::Unit, args, &[]))
            }
            "truncate" if is_vec => {
                let r = self.autoref(recv, true);
                Some(intrinsic(
                    self,
                    "truncate",
                    vec![r],
                    Ty::Unit,
                    args,
                    &[Ty::usize()],
                ))
            }
            "insert" if is_vec => {
                let r = self.autoref(recv, true);
                Some(intrinsic(
                    self,
                    "insert",
                    vec![r],
                    Ty::Unit,
                    args,
                    &[Ty::usize(), elem],
                ))
            }
            "remove" if is_vec => {
                let r = self.autoref(recv, true);
                Some(intrinsic(
                    self,
                    "remove",
                    vec![r],
                    elem,
                    args,
                    &[Ty::usize()],
                ))
            }
            // A drained element moved out where it lies, and the removal of
            // the drained range once its chain ends (see `iter`).
            "__take_at" if is_vec => {
                let r = self.autoref(recv, true);
                Some(intrinsic(
                    self,
                    "take_at",
                    vec![r],
                    elem,
                    args,
                    &[Ty::usize()],
                ))
            }
            "__drain_settle" if is_vec => {
                let r = self.autoref(recv, true);
                Some(intrinsic(
                    self,
                    "drain_settle",
                    vec![r],
                    Ty::Unit,
                    args,
                    &[Ty::usize(), Ty::usize()],
                ))
            }
            "swap_remove" if is_vec => {
                let r = self.autoref(recv, true);
                Some(intrinsic(
                    self,
                    "swap_remove",
                    vec![r],
                    elem,
                    args,
                    &[Ty::usize()],
                ))
            }
            "extend_from_slice" if is_vec => {
                let r = self.autoref(recv, true);
                Some(intrinsic(
                    self,
                    "extend_from_slice",
                    vec![r],
                    Ty::Unit,
                    args,
                    &[Ty::Ref(false, Box::new(Ty::Slice(Box::new(elem))))],
                ))
            }
            // The drained elements, as a `Vec` the caller iterates.
            "drain" if is_vec && args.len() == 1 => {
                let syn::Expr::Range(range) = a(0)? else {
                    self.error(
                        codes::UNSUPPORTED_EXPR,
                        span,
                        "`drain` takes a range written in place, such as `a..b` or `..`",
                    );
                    return Some(err_expr(span));
                };
                let r = self.autoref(recv, true);
                let lo = match &range.start {
                    Some(e) => quote::quote!(#e),
                    None => quote::quote!(0),
                };
                let hi = match (&range.end, &range.limits) {
                    (Some(e), syn::RangeLimits::Closed(_)) => quote::quote!((#e) + 1),
                    (Some(e), _) => quote::quote!(#e),
                    (None, _) => quote::quote!((*#v).len()),
                };
                expand!(r, {
                    let lo: usize = #lo;
                    let hi: usize = #hi;
                    if lo > hi || hi > (*#v).len() {
                        panic!("range end index {} out of range for slice of length {}", hi, (*#v).len());
                    }
                    let mut out = Vec::with_capacity(hi - lo);
                    let mut k = lo;
                    while k < hi {
                        out.push((*#v).remove(lo));
                        k += 1;
                    }
                    out
                })
            }
            "resize" if is_vec && args.len() == 2 => {
                let r = self.autoref(recv, true);
                let n = a(0)?;
                // The fill value is lowered once, as the element type.
                let fill = self.expr_coerce(a(1)?, &elem);
                let x = self.fresh_ident("fill");
                let body: syn::Expr = syn::parse_quote_spanned!(sp=> {
                    let n: usize = #n;
                    if n < (*#v).len() {
                        (*#v).truncate(n);
                    }
                    while (*#v).len() < n {
                        (*#v).push(#x.clone());
                    }
                });
                Some(self.with_bindings(
                    vec![(tmp.clone(), r, false), (x, fill, false)],
                    &body,
                    expected,
                    span,
                ))
            }
            // `false` past the module's heap budget, where a native
            // reservation runs out of memory.
            "try_reserve" | "try_reserve_exact" if is_vec && args.len() == 1 => {
                let r = self.autoref(recv, true);
                let reserved =
                    intrinsic(self, "try_reserve", vec![r], Ty::Bool, args, &[Ty::usize()]);
                let ok = self.fresh_ident("reserved");
                let body: syn::Expr = syn::parse_quote_spanned!(sp=> {
                    let ok: Result<(), ()> = if #ok { Ok(()) } else { Err(()) };
                    ok
                });
                Some(self.with_bindings(vec![(ok, reserved, false)], &body, expected, span))
            }
            "capacity" if is_vec => {
                let r = self.autoref(recv, false);
                Some(intrinsic(self, "capacity", vec![r], Ty::usize(), args, &[]))
            }
            "as_slice" if args.is_empty() => {
                let r = self.autoref(recv, false);
                Some(self.coerce(r, &Ty::Ref(false, Box::new(Ty::Slice(Box::new(elem))))))
            }
            "get" if args.len() == 1 => {
                let r = self.autoref(recv, false);
                let i = a(0)?;
                expand!(r, { let i: usize = #i; if i < (*#v).len() { Some(&(*#v)[i]) } else { None } })
            }
            "get_mut" if args.len() == 1 => {
                let r = self.autoref(recv, true);
                let i = a(0)?;
                expand!(r, { let i: usize = #i; if i < (*#v).len() { Some(&mut (*#v)[i]) } else { None } })
            }
            "first" if args.is_empty() => {
                let r = self.autoref(recv, false);
                expand!(r, if (*#v).len() > 0 { Some(&(*#v)[0]) } else { None })
            }
            "last" if args.is_empty() => {
                let r = self.autoref(recv, false);
                expand!(r, { let n = (*#v).len(); if n > 0 { Some(&(*#v)[n - 1]) } else { None } })
            }
            "first_mut" if args.is_empty() => {
                let r = self.autoref(recv, true);
                expand!(r, if (*#v).len() > 0 { Some(&mut (*#v)[0]) } else { None })
            }
            "last_mut" if args.is_empty() => {
                let r = self.autoref(recv, true);
                expand!(r, { let n = (*#v).len(); if n > 0 { Some(&mut (*#v)[n - 1]) } else { None } })
            }
            "contains" if args.len() == 1 => {
                let r = self.autoref(recv, false);
                let x = a(0)?;
                expand!(r, {
                    let needle = #x;
                    let mut found = false;
                    let mut i = 0usize;
                    while i < (*#v).len() {
                        if (*#v)[i] == *needle { found = true; break; }
                        i += 1;
                    }
                    found
                })
            }
            "swap" if args.len() == 2 => {
                let r = self.autoref(recv, true);
                let (i, j) = (a(0)?, a(1)?);
                expand!(r, { let i: usize = #i; let j: usize = #j; let t = (*#v)[i]; (*#v)[i] = (*#v)[j]; (*#v)[j] = t; })
            }
            "fill" if args.len() == 1 => {
                let r = self.autoref(recv, true);
                let x = a(0)?;
                expand!(r, { let x = #x; let mut i = 0usize; while i < (*#v).len() { (*#v)[i] = x; i += 1; } })
            }
            "reverse" if args.is_empty() => {
                let r = self.autoref(recv, true);
                expand!(r, {
                    let n = (*#v).len();
                    let mut i = 0usize;
                    while i < n / 2 { let t = (*#v)[i]; (*#v)[i] = (*#v)[n - 1 - i]; (*#v)[n - 1 - i] = t; i += 1; }
                })
            }
            "rotate_left" if args.len() == 1 => {
                let r = self.autoref(recv, true);
                let k = a(0)?;
                expand!(r, {
                    let n = (*#v).len();
                    let mid: usize = #k;
                    assert!(mid <= n);
                    if mid > 0 && mid < n {
                        let mut a = 0usize; let mut b = mid - 1;
                        while a < b { (*#v).swap(a, b); a += 1; b -= 1; }
                        let mut a = mid; let mut b = n - 1;
                        while a < b { (*#v).swap(a, b); a += 1; b -= 1; }
                        let mut a = 0usize; let mut b = n - 1;
                        while a < b { (*#v).swap(a, b); a += 1; b -= 1; }
                    }
                })
            }
            "rotate_right" if args.len() == 1 => {
                let r = self.autoref(recv, true);
                let k = a(0)?;
                expand!(r, {
                    let n = (*#v).len();
                    let k: usize = #k;
                    assert!(k <= n);
                    let mid = n - k;
                    if mid > 0 && mid < n {
                        let mut a = 0usize; let mut b = mid - 1;
                        while a < b { (*#v).swap(a, b); a += 1; b -= 1; }
                        let mut a = mid; let mut b = n - 1;
                        while a < b { (*#v).swap(a, b); a += 1; b -= 1; }
                        let mut a = 0usize; let mut b = n - 1;
                        while a < b { (*#v).swap(a, b); a += 1; b -= 1; }
                    }
                })
            }
            "sort" | "sort_unstable" if args.is_empty() => {
                let r = self.autoref(recv, true);
                expand!(r, {
                    let n = (*#v).len();
                    let mut i = 1usize;
                    while i < n {
                        let mut j = i;
                        while j > 0 && (*#v)[j] < (*#v)[j - 1] {
                            let t = (*#v)[j]; (*#v)[j] = (*#v)[j - 1]; (*#v)[j - 1] = t;
                            j -= 1;
                        }
                        i += 1;
                    }
                })
            }
            "sort_by_key" | "sort_unstable_by_key" if args.len() == 1 => {
                let r = self.autoref(recv, true);
                let kj = match inline_call(a(0)?, &[quote::quote!(&(*#v)[j])], sp) {
                    Ok(e) => e,
                    Err(m) => return Some(self.closure_arg_error(span, m)),
                };
                let kp = match inline_call(a(0)?, &[quote::quote!(&(*#v)[j - 1])], sp) {
                    Ok(e) => e,
                    Err(m) => return Some(self.closure_arg_error(span, m)),
                };
                expand!(r, {
                    let n = (*#v).len();
                    let mut i = 1usize;
                    while i < n {
                        let mut j = i;
                        while j > 0 && #kj < #kp {
                            let t = (*#v)[j]; (*#v)[j] = (*#v)[j - 1]; (*#v)[j - 1] = t;
                            j -= 1;
                        }
                        i += 1;
                    }
                })
            }
            "sort_by" | "sort_unstable_by" if args.len() == 1 => {
                let r = self.autoref(recv, true);
                let c = match inline_call(
                    a(0)?,
                    &[quote::quote!(&(*#v)[j]), quote::quote!(&(*#v)[j - 1])],
                    sp,
                ) {
                    Ok(e) => e,
                    Err(m) => return Some(self.closure_arg_error(span, m)),
                };
                expand!(r, {
                    let n = (*#v).len();
                    let mut i = 1usize;
                    while i < n {
                        let mut j = i;
                        while j > 0 && (#c).is_lt() {
                            let t = (*#v)[j]; (*#v)[j] = (*#v)[j - 1]; (*#v)[j - 1] = t;
                            j -= 1;
                        }
                        i += 1;
                    }
                })
            }
            "retain" if is_vec && args.len() == 1 => {
                let r = self.autoref(recv, true);
                let p = match inline_call(a(0)?, &[quote::quote!(&(*#v)[i])], sp) {
                    Ok(e) => e,
                    Err(m) => return Some(self.closure_arg_error(span, m)),
                };
                expand!(r, {
                    let mut i = 0usize;
                    while i < (*#v).len() {
                        if #p { i += 1; } else { (*#v).remove(i); }
                    }
                })
            }
            "copy_from_slice" | "clone_from_slice" if args.len() == 1 => {
                let r = self.autoref(recv, true);
                let x = a(0)?;
                let copy = if name == "copy_from_slice" {
                    quote::quote!((*__src)[__i])
                } else {
                    quote::quote!((*__src)[__i].clone())
                };
                let message = format!(
                    "{name}: source slice length ({{}}) does not match destination slice length ({{}})"
                );
                expand!(r, {
                    let __src = #x;
                    if (*__src).len() != (*#v).len() {
                        panic!(#message, (*__src).len(), (*#v).len());
                    }
                    let mut __i = 0usize;
                    while __i < (*#v).len() { (*#v)[__i] = #copy; __i += 1; }
                })
            }
            "copy_within" if args.len() == 2 => {
                let syn::Expr::Range(range) = a(0)? else {
                    self.error(
                        codes::UNSUPPORTED_EXPR,
                        span,
                        "`copy_within` takes a range written in place, such as `a..b` or `..`",
                    );
                    return Some(err_expr(span));
                };
                let r = self.autoref(recv, true);
                let lo = match &range.start {
                    Some(e) => quote::quote!(#e),
                    None => quote::quote!(0),
                };
                let hi = match (&range.end, &range.limits) {
                    (Some(e), syn::RangeLimits::Closed(_)) => quote::quote!((#e) + 1),
                    (Some(e), _) => quote::quote!(#e),
                    (None, _) => quote::quote!((*#v).len()),
                };
                let dest = a(1)?;
                expand!(r, {
                    let __lo: usize = #lo;
                    let __hi: usize = #hi;
                    let __dest: usize = #dest;
                    let __n = (*#v).len();
                    if __lo > __hi {
                        panic!("slice index starts at {} but ends at {}", __lo, __hi);
                    }
                    if __hi > __n {
                        panic!("range end index {} out of range for slice of length {}", __hi, __n);
                    }
                    if __dest > __n - (__hi - __lo) {
                        panic!("dest is out of bounds");
                    }
                    if __dest <= __lo {
                        let mut __k = 0usize;
                        while __k < __hi - __lo { (*#v)[__dest + __k] = (*#v)[__lo + __k]; __k += 1; }
                    } else {
                        let mut __k = __hi - __lo;
                        while __k > 0 { __k -= 1; (*#v)[__dest + __k] = (*#v)[__lo + __k]; }
                    }
                })
            }
            "to_vec" if args.is_empty() => {
                let r = self.autoref(recv, false);
                expand!(r, {
                    let mut out = Vec::new();
                    let mut i = 0usize;
                    while i < (*#v).len() { out.push((*#v)[i]); i += 1; }
                    out
                })
            }
            "iter" | "iter_mut" | "into_iter" | "chars" | "bytes" => {
                self.push_diag(Diagnostic::error(
                    codes::UNBOUNDED_ITERATOR,
                    span,
                    format!(
                        "`.{name}()` produces an iterator that must be consumed in `for`, a terminal, a local binding, or a returned `impl Iterator`"
                    ),
                ));
                Some(err_expr(span))
            }
            _ => None,
        }
    }

    // ------------------------------------------------------------ macros

    /// Message of a `panic!`-like macro: `None` without arguments and no
    /// prefix, a string literal when there is nothing to format, otherwise
    /// a `format!` result. `prefix` is joined with `": "` as in std.
    fn panic_message(&mut self, tokens: &TokenStream, prefix: &str, span: Span) -> Option<Expr> {
        let args = Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated
            .parse2(tokens.clone())
            .map(|p| p.into_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        let str_ty = Ty::Ref(false, Box::new(Ty::Str));
        let lit = |s: String| mk(ExprKind::Lit(Lit::Str(s)), str_ty.clone(), span);
        let Some(first) = args.first() else {
            return Some(lit(if prefix.is_empty() {
                "explicit panic".into()
            } else {
                prefix.into()
            }));
        };
        let fmt = match first {
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(s),
                ..
            }) => s.value(),
            other => {
                // `panic!(value)` style: show the value.
                let e = self.trap_message(other);
                return Some(e);
            }
        };
        let joined = if prefix.is_empty() {
            fmt
        } else {
            format!("{prefix}: {fmt}")
        };
        let has_placeholders = joined.replace("{{", "").replace("}}", "").contains('{');
        if args.len() == 1 && !has_placeholders {
            return Some(lit(joined.replace("{{", "{").replace("}}", "}")));
        }
        let rest = &args[1..];
        let l = syn::LitStr::new(&joined, PSpan::call_site());
        let e: syn::Expr = syn::parse_quote_spanned!(PSpan::call_site()=> format!(#l #(, #rest)*));
        Some(self.expr(&e, Some(&Ty::String)))
    }

    /// A message expression given as `&str` or `String`.
    pub(crate) fn trap_message(&mut self, m: &syn::Expr) -> Expr {
        let e = self.expr(m, None);
        match self.shallow(&e.ty) {
            Ty::String => e,
            _ => self.coerce(e, &Ty::Ref(false, Box::new(Ty::Str))),
        }
    }

    /// What `module_path!()` gives in the module being checked: the crate
    /// name (the root file's stem, or its package directory for a `lib.rs`
    /// or `main.rs` under `src/`) and the module's path in the crate.
    fn module_path(&self) -> String {
        let krate = &self.cx.krate;
        let root = std::path::Path::new(krate.sources.path(crate::diag::FileId(0)));
        let stem = root
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("module");
        let name = if matches!(stem, "lib" | "main") {
            root.parent()
                .filter(|dir| dir.file_name().is_some_and(|n| n == "src"))
                .and_then(|src| src.parent()?.file_name()?.to_str())
                .unwrap_or(stem)
        } else {
            stem
        };
        let name = name.replace('-', "_");
        let inner = krate.path_of(self.module);
        if inner.is_empty() {
            name
        } else {
            format!("{name}::{inner}")
        }
    }

    pub fn macro_expr(&mut self, mac: &syn::Macro, expected: Option<&Ty>, span: Span) -> Expr {
        let name = mac
            .path
            .segments
            .last()
            .map(|s| s.ident.unraw().to_string())
            .unwrap_or_default();
        let parse_args = |tokens: &TokenStream| -> syn::Result<Vec<syn::Expr>> {
            let p =
                Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated.parse2(tokens.clone())?;
            Ok(p.into_iter().collect())
        };
        match name.as_str() {
            "include_str" | "include_bytes" => self.include_macro(mac, &name, expected, span),
            "__mir_iter_shape" => match syn::parse2::<syn::Expr>(mac.tokens.clone()) {
                Ok(e) => self.iterator_return(&e, span),
                Err(_) => super::expr::err_expr(span),
            },
            "__mir_trap" => {
                let args = parse_args(&mac.tokens).unwrap_or_default();
                let code: u32 = match args.first() {
                    Some(syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Int(i),
                        ..
                    })) => i.base10_parse().unwrap_or(1),
                    _ => 1,
                };
                let msg = args.get(1).map(|m| Box::new(self.trap_message(m)));
                let kind = match code {
                    2 => TrapKind::UnwrapNone,
                    3 => TrapKind::UnwrapErr,
                    4 => TrapKind::AssertFailed,
                    5 => TrapKind::Unreachable,
                    6 => TrapKind::Todo,
                    _ => TrapKind::Panic,
                };
                mk(ExprKind::Trap(kind, msg), Ty::Never, span)
            }
            "panic" | "unreachable" | "todo" | "unimplemented" => {
                let kind = match name.as_str() {
                    "panic" => TrapKind::Panic,
                    "unreachable" => TrapKind::Unreachable,
                    _ => TrapKind::Todo,
                };
                let prefix = match name.as_str() {
                    "panic" => "",
                    "unreachable" => "internal error: entered unreachable code",
                    "todo" => "not yet implemented",
                    _ => "not implemented",
                };
                let msg = self.panic_message(&mac.tokens, prefix, span);
                mk(ExprKind::Trap(kind, msg.map(Box::new)), Ty::Never, span)
            }
            "assert" | "debug_assert" => {
                let Ok(args) = parse_args(&mac.tokens) else {
                    self.error(codes::MACRO_EXPANSION, span, "malformed `assert!`");
                    return err_expr(span);
                };
                let Some(cond) = args.first() else {
                    self.error(codes::MACRO_EXPANSION, span, "`assert!` needs a condition");
                    return err_expr(span);
                };
                let c = self.expr_coerce(cond, &Ty::Bool);
                if name == "debug_assert" {
                    // Release builds do not evaluate `debug_assert!`.
                    return unit(span);
                }
                let not = mk(ExprKind::Unary(UnOp::Not, Box::new(c)), Ty::Bool, span);
                let msg = if args.len() > 1 {
                    let rest: TokenStream = args[1..].iter().map(|a| quote::quote!(#a,)).collect();
                    self.panic_message(&rest, "", span)
                } else {
                    let text = format!("assertion failed: {}", quote::quote!(#cond));
                    Some(mk(
                        ExprKind::Lit(Lit::Str(text)),
                        Ty::Ref(false, Box::new(Ty::Str)),
                        span,
                    ))
                };
                let trap = mk(
                    ExprKind::Trap(TrapKind::AssertFailed, msg.map(Box::new)),
                    Ty::Never,
                    span,
                );
                mk(
                    ExprKind::If {
                        cond: Box::new(not),
                        then: Box::new(trap),
                        otherwise: None,
                    },
                    Ty::Unit,
                    span,
                )
            }
            "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" => {
                let Ok(args) = parse_args(&mac.tokens) else {
                    self.error(codes::MACRO_EXPANSION, span, "malformed assertion");
                    return err_expr(span);
                };
                if args.len() < 2 {
                    self.error(codes::MACRO_EXPANSION, span, "assertion needs two values");
                    return err_expr(span);
                }
                let (l, r) = (&args[0], &args[1]);
                let op = if name.ends_with("_eq") {
                    quote::quote!(==)
                } else {
                    quote::quote!(!=)
                };
                let text = format!(
                    "assertion `left {} right` failed\n  left: {{:?}}\n right: {{:?}}",
                    if name.ends_with("_eq") { "==" } else { "!=" }
                );
                let body: syn::Expr = syn::parse_quote_spanned!(PSpan::call_site()=> {
                    let __mir_l = &#l;
                    let __mir_r = &#r;
                    if !(*__mir_l #op *__mir_r) {
                        __mir_trap!(4, format!(#text, __mir_l, __mir_r))
                    }
                });
                let e = self.expr(&body, Some(&Ty::Unit));
                if name.starts_with("debug_") {
                    return unit(span);
                }
                e
            }
            "matches" => {
                let parsed = (|input: syn::parse::ParseStream| {
                    let e: syn::Expr = input.parse()?;
                    input.parse::<syn::Token![,]>()?;
                    let p = syn::Pat::parse_multi_with_leading_vert(input)?;
                    let guard = if input.peek(syn::Token![if]) {
                        input.parse::<syn::Token![if]>()?;
                        Some(input.parse::<syn::Expr>()?)
                    } else {
                        None
                    };
                    let _ = input.parse::<Option<syn::Token![,]>>()?;
                    Ok((e, p, guard))
                })
                .parse2(mac.tokens.clone());
                let Ok((e, p, guard)) = parsed else {
                    self.error(codes::MACRO_EXPANSION, span, "malformed `matches!`");
                    return err_expr(span);
                };
                let g = guard.map(|g| quote::quote!(if #g));
                let body: syn::Expr = syn::parse_quote_spanned!(PSpan::call_site()=> match #e { #p #g => true, _ => false });
                self.expr(&body, Some(&Ty::Bool))
            }
            "vec" => self.vec_macro(mac, expected, span),
            // A registration of a typed `#[install]` (see `hir::install`).
            "__mirui_setup" => self.setup_registration(&mac.tokens, span),
            // `let v = animated!(..);` and `v.get()` in a `#[compose]` (see
            // `FnCx::compose_body`).
            "__mirui_animated" => self.animated_signal(&mac.tokens, span),
            "__mirui_animated_get" => self.animated_read(&mac.tokens, span),
            // `x?` in an inlined closure body (see `rewrite_tries`).
            "__mir_try" => {
                let parsed = (|input: syn::parse::ParseStream| {
                    let label: syn::Lifetime = input.parse()?;
                    input.parse::<syn::Token![,]>()?;
                    let e: syn::Expr = input.parse()?;
                    Ok((label, e))
                })
                .parse2(mac.tokens.clone());
                let Ok((label, e)) = parsed else {
                    self.error(codes::MACRO_EXPANSION, span, "malformed `?`");
                    return err_expr(span);
                };
                let v = self.expr(&e, None);
                let vt = self.shallow(&v.ty);
                let tmp = self.fresh_ident("try");
                let sp = PSpan::call_site();
                let body: syn::Expr = match &vt {
                    Ty::Option(_) => syn::parse_quote_spanned!(sp=>
                        match #tmp { Some(v) => v, None => break #label None }),
                    Ty::Result(..) => syn::parse_quote_spanned!(sp=>
                        match #tmp { Ok(v) => v, Err(e) => break #label Err(e) }),
                    Ty::Error => return err_expr(span),
                    other => {
                        let shown = self.show(other);
                        self.error(
                            codes::QUESTION_MARK_CONTEXT,
                            span,
                            format!(
                                "`?` on `{shown}` in a closure; it applies to `Option` and `Result`"
                            ),
                        );
                        return err_expr(span);
                    }
                };
                self.with_bindings(vec![(tmp, v, false)], &body, expected, span)
            }
            // The tokens native `style!` expands to.
            "style" => {
                let at = mac
                    .path
                    .segments
                    .last()
                    .map_or(mac.delimiter.span().join(), |s| s.ident.span());
                let expanded = crate::style_expand::expand_dynamic(mac.tokens.clone())
                    .map(|t| respan_generated(t, at))
                    .and_then(syn::parse2::<syn::Expr>);
                match expanded {
                    Ok(e) => {
                        let outer = std::mem::replace(&mut self.style_builders, true);
                        let lowered = self.expr(&e, expected);
                        self.style_builders = outer;
                        lowered
                    }
                    Err(e) => {
                        self.error(codes::MACRO_EXPANSION, span, e.to_string());
                        err_expr(span)
                    }
                }
            }
            // `format_args!` where a value is displayed (a text binding):
            // the formatted string it displays as.
            "format" | "format_args" => self.format_macro(&mac.tokens, None, span),
            "write" | "writeln" => {
                let parsed = (|input: syn::parse::ParseStream| {
                    let dst: syn::Expr = input.parse()?;
                    input.parse::<syn::Token![,]>()?;
                    let rest: TokenStream = input.parse()?;
                    Ok((dst, rest))
                })
                .parse2(mac.tokens.clone());
                let Ok((dst, rest)) = parsed else {
                    self.error(codes::MACRO_EXPANSION, span, "malformed `write!`");
                    return err_expr(span);
                };
                let d = self.expr(&dst, None);
                // Into a `Formatter`: its buffer, and `fmt::Result`.
                if self.is_formatter(&d.ty) {
                    let f = self.fresh_ident("fmtdst");
                    let mac = quote::format_ident!("{name}");
                    let body: syn::Expr = syn::parse_quote_spanned!(PSpan::call_site()=> {
                        let _ = #mac!(&mut (*#f).buf, #rest);
                        let r: __FmtResult = Ok(());
                        r
                    });
                    let d = match self.shallow(&d.ty) {
                        Ty::Ref(true, _) => d,
                        _ => self.autoref(d, true),
                    };
                    return self.with_bindings(vec![(f, d, false)], &body, expected, span);
                }
                let d = match self.shallow(&d.ty) {
                    Ty::Ref(true, _) => d,
                    _ => self.autoref(d, true),
                };
                let d = self.coerce(d, &Ty::Ref(true, Box::new(Ty::String)));
                let s = self.format_macro(&rest, Some((d, name == "writeln")), span);
                let ok = mk(
                    ExprKind::LangVariant {
                        variant: 0,
                        value: Some(Box::new(unit(span))),
                    },
                    Ty::Result(Box::new(Ty::Unit), Box::new(Ty::Unit)),
                    span,
                );
                mk(
                    ExprKind::Block(Block {
                        stmts: vec![Stmt::Expr(s)],
                        tail: Some(Box::new(ok)),
                    }),
                    Ty::Result(Box::new(Ty::Unit), Box::new(Ty::Unit)),
                    span,
                )
            }
            "println" | "print" | "eprintln" | "eprint" | "dbg" => {
                self.error(
                    codes::PRINT_MACRO,
                    span,
                    format!("`{name}!` is not available in dynamic modules"),
                );
                err_expr(span)
            }
            "concat" | "stringify" => {
                let text = if name == "stringify" {
                    mac.tokens.to_string()
                } else {
                    match parse_args(&mac.tokens) {
                        Ok(args) => args
                            .iter()
                            .map(|a| match a {
                                syn::Expr::Lit(l) => match &l.lit {
                                    syn::Lit::Str(s) => s.value(),
                                    syn::Lit::Int(i) => i.to_string(),
                                    syn::Lit::Bool(b) => b.value.to_string(),
                                    syn::Lit::Char(c) => c.value().to_string(),
                                    _ => String::new(),
                                },
                                _ => String::new(),
                            })
                            .collect(),
                        Err(_) => String::new(),
                    }
                };
                mk(
                    ExprKind::Lit(Lit::Str(text)),
                    Ty::Ref(false, Box::new(Ty::Str)),
                    span,
                )
            }
            _ => {
                if let Some(expanded) = self.expand_user_macro(mac, &name, expected, span) {
                    return expanded;
                }
                let at = syn::spanned::Spanned::span(&mac.path);
                let module_path = || self.module_path();
                if let Some(expansion) = framework_macro(&name, &mac.tokens, at, &module_path) {
                    return match expansion {
                        Ok(e) => self.expr(&e, expected),
                        Err(msg) => {
                            self.error(codes::MACRO_EXPANSION, span, msg);
                            err_expr(span)
                        }
                    };
                }
                if name == "com" {
                    // Native `com!` reads through the composition's `cx`.
                    self.push_diag(
                        Diagnostic::error(
                            codes::UNSUPPORTED_EXPR,
                            span,
                            "`com!` reads a component only in the `let` statements of a \
                             `#[compose]` function",
                        )
                        .help(
                            "match it there with `if let Some(c) = com!(entity, T)`, \
                             `let Some(c) = com!(entity, T) else { .. }` or \
                             `com!(entity, T).is_some()`; systems and handlers read \
                             components through `query!` parameters",
                        ),
                    );
                    return err_expr(span);
                }
                self.push_diag(
                    Diagnostic::error(
                        codes::UNSUPPORTED_EXPR,
                        span,
                        format!("macro `{name}!` is not supported in dynamic modules"),
                    )
                    .help(
                        "dynamic modules expand the `macro_rules!` macros they define and the standard \
                         ones (`format!`, `vec!`, `assert!`, `matches!`, ..); define this one with \
                         `macro_rules!` in the module or write out what it expands to",
                    ),
                );
                err_expr(span)
            }
        }
    }

    #[inline(never)]
    fn expand_user_macro_step(
        &mut self,
        mod_prefix: &str,
        initial: &syn::Macro,
        initial_name: &str,
        span: Span,
    ) -> Result<Option<Box<syn::Block>>, ()> {
        let mut cur_mac = initial.clone();
        let mut cur_name = initial_name.to_string();
        loop {
            let Some(def) = self.cx.macros.resolve(mod_prefix, &cur_mac.path).cloned() else {
                return Ok(None);
            };
            if let Err(msg) = self
                .cx
                .macro_budget
                .enter_depth(self.macro_depth, &cur_name)
            {
                self.error(codes::MACRO_EXPANSION, span, msg);
                return Err(());
            }
            let tokens = match def.expand_with_budget(&cur_mac.tokens, &mut self.cx.macro_budget) {
                Ok(tokens) => tokens,
                Err(msg) => {
                    self.error(codes::MACRO_EXPANSION, span, msg);
                    return Err(());
                }
            };
            let wrapped: syn::Result<syn::File> =
                syn::parse2(quote::quote!(fn __miril_macro_expr() { #tokens }));
            let mut temp = match wrapped {
                Ok(temp) => temp,
                Err(e) => {
                    self.error(
                        codes::MACRO_EXPANSION,
                        span,
                        format!("expansion of `{cur_name}!` is not an expression: {e}"),
                    );
                    return Err(());
                }
            };
            crate::hir::cfg::strip(&mut temp);
            if !self.cx.check_expanded_file(self.file, &temp) {
                return Err(());
            }
            let Some(syn::Item::Fn(item_fn)) = temp.items.into_iter().next() else {
                self.error(
                    codes::MACRO_EXPANSION,
                    span,
                    format!("expansion of `{cur_name}!` is not an expression"),
                );
                return Err(());
            };
            self.macro_depth += 1;
            // Iteratively follow direct tail-macro chains (`a!()` -> `b!()`)
            // without growing the Rust call stack across `expr`/`block`.
            if item_fn.block.stmts.len() == 1 {
                let next = match &item_fn.block.stmts[0] {
                    syn::Stmt::Expr(syn::Expr::Macro(m), None) => Some(&m.mac),
                    syn::Stmt::Macro(m) if m.semi_token.is_none() => Some(&m.mac),
                    _ => None,
                };
                if let Some(next_mac) = next
                    && self.cx.macros.resolve(mod_prefix, &next_mac.path).is_some()
                {
                    cur_name = next_mac
                        .path
                        .segments
                        .last()
                        .map(|s| s.ident.to_string())
                        .unwrap_or_default();
                    cur_mac = next_mac.clone();
                    continue;
                }
            }
            return Ok(Some(item_fn.block));
        }
    }

    #[inline(never)]
    fn expand_user_macro(
        &mut self,
        initial: &syn::Macro,
        initial_name: &str,
        expected: Option<&Ty>,
        span: Span,
    ) -> Option<Expr> {
        let named_mod = self.cx.krate.named_module(self.module);
        let mod_prefix = self.cx.krate.path_of(named_mod);
        self.cx.macros.resolve(&mod_prefix, &initial.path)?;

        if self.macro_stack_depth >= crate::hir::macros::DEFAULT_MAX_EXPR_STACK_DEPTH {
            self.error(
                codes::MACRO_EXPANSION,
                span,
                format!(
                    "macro expansion recursion limit ({}) reached while expanding `{initial_name}!`",
                    crate::hir::macros::DEFAULT_MAX_EXPR_STACK_DEPTH
                ),
            );
            return Some(err_expr(span));
        }
        let saved_depth = self.macro_depth;
        let block = match self.expand_user_macro_step(&mod_prefix, initial, initial_name, span) {
            Ok(Some(block)) => block,
            Ok(None) => {
                self.macro_depth = saved_depth;
                return None;
            }
            Err(()) => {
                self.macro_depth = saved_depth;
                return Some(err_expr(span));
            }
        };
        self.macro_stack_depth += 1;
        let out = self.block(&block, expected);
        self.macro_stack_depth -= 1;
        self.macro_depth = saved_depth;
        Some(out)
    }

    /// Whether `ty` is the prelude's `Formatter` or a reference to it.
    pub(crate) fn is_formatter(&mut self, ty: &Ty) -> bool {
        let t = match self.shallow(ty) {
            Ty::Ref(_, inner) => self.shallow(&inner),
            t => t,
        };
        matches!(t, Ty::Adt(id)
            if self.cx.def(id).name == "Formatter"
                && self.cx.def(id).parent == Some(self.cx.krate.prelude))
    }

    fn vec_macro(&mut self, mac: &syn::Macro, expected: Option<&Ty>, span: Span) -> Expr {
        let elem_exp = expected.map(|t| self.shallow(t)).and_then(|t| match t {
            Ty::Vec(e) => Some(*e),
            _ => None,
        });
        let elem = elem_exp.unwrap_or_else(|| self.vars.general());
        // `vec![x; n]`.
        let repeat = (|input: syn::parse::ParseStream| {
            let e: syn::Expr = input.parse()?;
            input.parse::<syn::Token![;]>()?;
            let n: syn::Expr = input.parse()?;
            Ok((e, n))
        })
        .parse2(mac.tokens.clone());
        if let Ok((e, n)) = repeat {
            let v = self.expr_coerce(&e, &elem);
            let n = self.expr_coerce(&n, &Ty::usize());
            return mk(
                ExprKind::VecRepeat(Box::new(v), Box::new(n)),
                Ty::Vec(Box::new(elem)),
                span,
            );
        }
        let items =
            Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated.parse2(mac.tokens.clone());
        let Ok(items) = items else {
            self.error(codes::MACRO_EXPANSION, span, "malformed `vec!`");
            return err_expr(span);
        };
        let vals = items.iter().map(|e| self.expr_coerce(e, &elem)).collect();
        mk(ExprKind::VecLit(vals), Ty::Vec(Box::new(elem)), span)
    }
}

/// The hidden field behind a range bound accessor (`start` / `end`).
fn range_bound(name: &str) -> Option<&'static str> {
    if name == "start" {
        Some("__lo")
    } else if name == "end" {
        Some("__hi")
    } else {
        None
    }
}

/// Give the tokens a macro expansion generated (zero-width spans) the span
/// of the invocation; tokens taken from its input keep theirs.
fn respan_generated(tokens: TokenStream, at: PSpan) -> TokenStream {
    tokens
        .into_iter()
        .map(|mut tt| {
            let generated = tt.span().start() == tt.span().end();
            if let proc_macro2::TokenTree::Group(g) = &tt {
                let mut inner =
                    proc_macro2::Group::new(g.delimiter(), respan_generated(g.stream(), at));
                inner.set_span(if generated { at } else { g.span() });
                tt = proc_macro2::TokenTree::Group(inner);
            } else if generated {
                tt.set_span(at);
            }
            tt
        })
        .collect()
}

/// The expression a framework macro expands to, as its native definition
/// expands it: `tr!` builds a `Phrase`, the log macros record through the
/// gate and entry native records use, `path!` and `scene!` fold their
/// geometry to constant data through the expansion the procedural macros
/// use. `None` for a name that is not one of them.
fn framework_macro(
    name: &str,
    tokens: &TokenStream,
    at: PSpan,
    module_path: &dyn Fn() -> String,
) -> Option<Result<syn::Expr, String>> {
    let expansion = match name {
        "tr" => tr_macro(tokens),
        "t" => t_macro(tokens),
        "error" => log_macro("Error", tokens, module_path),
        "warn" => log_macro("Warn", tokens, module_path),
        "info" => log_macro("Info", tokens, module_path),
        "debug" => log_macro("Debug", tokens, module_path),
        "trace" => log_macro("Trace", tokens, module_path),
        // The native expansions name their data through a block `const`;
        // a borrowed array of the same constants is promoted to the same
        // `'static` data.
        "path" => crate::vector::path_commands(tokens.clone())
            .map(|cmds| quote::quote!(::mirui::render::path::Path::from_static(&[#(#cmds),*]))),
        "scene" => crate::vector::scene_ops(tokens.clone()).map(|ops| quote::quote!(&[#(#ops),*])),
        _ => return None,
    };
    Some(
        expansion
            .and_then(|tokens| syn::parse2::<syn::Expr>(respan_generated(tokens, at)))
            .map_err(|e| format!("`{name}!`: {e}")),
    )
}

/// `tr!(en: $en:expr, zh: $zh:expr $(,)?)` =>
/// `$crate::core::i18n::Phrase::new($en, $zh)`.
fn tr_macro(tokens: &TokenStream) -> syn::Result<TokenStream> {
    let parse = |input: syn::parse::ParseStream| -> syn::Result<(syn::Expr, syn::Expr)> {
        let mut words = Vec::with_capacity(2);
        for (i, key) in ["en", "zh"].into_iter().enumerate() {
            if i > 0 {
                input.parse::<syn::Token![,]>()?;
            }
            let ident: syn::Ident = input.parse()?;
            if ident != key {
                return Err(syn::Error::new(
                    ident.span(),
                    format!("expected `{key}:`, as in `tr!(en: \"..\", zh: \"..\")`"),
                ));
            }
            input.parse::<syn::Token![:]>()?;
            words.push(input.parse::<syn::Expr>()?);
        }
        if input.peek(syn::Token![,]) {
            input.parse::<syn::Token![,]>()?;
        }
        let zh = words.pop().expect("two words");
        let en = words.pop().expect("two words");
        Ok((en, zh))
    };
    let (en, zh) = parse.parse2(tokens.clone())?;
    Ok(quote::quote!(::mirui::core::i18n::Phrase::new(#en, #zh)))
}

/// `t!($key:literal)` => `$crate::core::i18n::Localized::new($key)`.
fn t_macro(tokens: &TokenStream) -> syn::Result<TokenStream> {
    let key: syn::LitStr = syn::parse2(tokens.clone())?;
    Ok(quote::quote!(::mirui::core::i18n::Localized::new(#key)))
}

/// `warn!([target: $target:expr,] $($arg:tt)+)` and its siblings: when
/// `log_enabled(level, target)` holds, format the message and `log` it, so
/// a disabled level formats nothing, as native. The target defaults to the
/// writing module's `module_path!()`.
fn log_macro(
    level: &str,
    tokens: &TokenStream,
    module_path: &dyn Fn() -> String,
) -> syn::Result<TokenStream> {
    let parse = |input: syn::parse::ParseStream| -> syn::Result<(Option<syn::Expr>, TokenStream)> {
        let target = if input.peek(syn::Ident) && input.peek2(syn::Token![:]) {
            let key: syn::Ident = input.fork().parse()?;
            if key == "target" {
                input.parse::<syn::Ident>()?;
                input.parse::<syn::Token![:]>()?;
                let target = input.parse::<syn::Expr>()?;
                input.parse::<syn::Token![,]>()?;
                Some(target)
            } else {
                None
            }
        } else {
            None
        };
        let args: TokenStream = input.parse()?;
        if args.is_empty() {
            return Err(input.error("expected a format string"));
        }
        Ok((target, args))
    };
    let (target, args) = parse.parse2(tokens.clone())?;
    let target = match target {
        Some(t) => quote::quote!(#t),
        None => {
            let path = module_path();
            quote::quote!(#path)
        }
    };
    let level = syn::Ident::new(level, PSpan::call_site());
    Ok(quote::quote!({
        if ::mirui::__macro_support::log_enabled(::mirui::core::log::Level::#level, #target) {
            ::mirui::__macro_support::log(
                ::mirui::core::log::Level::#level,
                #target,
                &::std::format!(#args),
            );
        }
    }))
}

use crate::hir::DefKind;
use crate::resolve_names::{Ns, Res};

impl FnCx<'_, '_> {
    /// `__mirui_setup!(system | timer, path, args..)`: register the
    /// module's `#[system]` or `#[timer]` at `path` with its installation
    /// arguments, a call of the built-in `setup::{kind}::{path}`.
    /// `animated!(transition, value)` bound to `name`: a signal presenting
    /// `value` through `transition`, its owner bound when the blueprint
    /// mounts.
    fn animated_signal(&mut self, tokens: &TokenStream, span: Span) -> Expr {
        let parsed = (|input: syn::parse::ParseStream| {
            let name: syn::Ident = input.parse()?;
            input.parse::<syn::Token![,]>()?;
            let rest: TokenStream = input.parse()?;
            Ok((name, rest))
        })
        .parse2(tokens.clone());
        let parsed = parsed.and_then(|(name, rest)| {
            let mac: syn::Macro = syn::parse_quote!(animated!(#rest));
            crate::expr_macro::parse_animated(&mac).map(|a| (name, a))
        });
        let (name, crate::expr_macro::Animated { transition, value }) = match parsed {
            Ok(p) => p,
            Err(e) => {
                self.error(codes::MACRO_EXPANSION, span, e.to_string());
                return err_expr(span);
            }
        };
        let Some(desc) = self.cx.catalog.find_type("mirui", "Transition") else {
            self.error(
                codes::UNKNOWN_EXTERN,
                span,
                "`Transition` is missing from the API catalog",
            );
            return err_expr(span);
        };
        let transition_ty = self.cx.extern_ty("mirui", desc);
        let transition = self.expr_coerce(&transition, &transition_ty);
        let mut value = self.expr(&value, None);
        if matches!(self.shallow(&value.ty), Ty::Infer(_)) {
            value = self.coerce(value, &Ty::Int(IntTy::I32));
        }
        let ty = self.shallow(&value.ty);
        let animatable = match &ty {
            Ty::Int(IntTy::I32 | IntTy::U8) | Ty::Error => true,
            Ty::Extern(x) => ["Fixed", "Color", "Dimension", "FontSize"].contains(&x.desc.name),
            _ => false,
        };
        if !animatable {
            let shown = self.show(&ty);
            self.error(
                codes::TRAIT_BOUND,
                value.span,
                format!("the trait bound `{shown}: Animatable` is not satisfied"),
            );
        }
        self.animated.push((name.unraw().to_string(), ty));
        mk(
            ExprKind::Call {
                callee: Callee::Intrinsic("compose::animated".into()),
                args: vec![transition, value],
            },
            Ty::Int(IntTy::U32),
            span,
        )
    }

    /// `v.get()` of the animated local `v`: the value it presents now.
    fn animated_read(&mut self, tokens: &TokenStream, span: Span) -> Expr {
        let Ok(name) = syn::parse2::<syn::Ident>(tokens.clone()) else {
            self.error(codes::MACRO_EXPANSION, span, "malformed animated read");
            return err_expr(span);
        };
        let name = name.unraw().to_string();
        let found = self
            .animated
            .iter()
            .rev()
            .find(|(n, _)| *n == name)
            .map(|(_, t)| t.clone());
        let (Some(ty), Some(local)) = (found, self.lookup_local(&name)) else {
            self.error(
                codes::UNRESOLVED_NAME,
                span,
                format!("cannot find value `{name}` in this scope"),
            );
            return err_expr(span);
        };
        let lty = self.locals[local.0 as usize].ty.clone();
        mk(
            ExprKind::Call {
                callee: Callee::Intrinsic("compose::animated_get".into()),
                args: vec![mk(ExprKind::Local(local), lty, span)],
            },
            ty,
            span,
        )
    }

    fn setup_registration(&mut self, tokens: &TokenStream, span: Span) -> Expr {
        let parsed = (|input: syn::parse::ParseStream| {
            let kind: syn::Ident = input.parse()?;
            input.parse::<syn::Token![,]>()?;
            if kind == "style_sheet" {
                let sheet: syn::Expr = input.parse()?;
                input.parse::<Option<syn::Token![,]>>()?;
                return Ok((kind, None, vec![sheet]));
            }
            let path: syn::Path = input.parse()?;
            let mut args = Vec::new();
            while input.parse::<Option<syn::Token![,]>>()?.is_some() {
                if input.is_empty() {
                    break;
                }
                args.push(input.parse::<syn::Expr>()?);
            }
            Ok((kind, Some(path), args))
        })
        .parse2(tokens.clone());
        let Ok((kind, path, args)) = parsed else {
            self.error(
                codes::MACRO_EXPANSION,
                span,
                "malformed installer registration",
            );
            return err_expr(span);
        };
        let Some(path) = path else {
            // `app.with_style_sheet(sheet)`: the native sheet moves into the
            // module's installation.
            let Some(desc) = self.cx.catalog.find_type("mirui", "StyleSheet") else {
                self.error(
                    codes::UNKNOWN_EXTERN,
                    span,
                    "`StyleSheet` is missing from the API catalog",
                );
                return err_expr(span);
            };
            let sheet_ty = self.cx.extern_ty("mirui", desc);
            let sheet = self.expr_coerce(&args[0], &sheet_ty);
            return mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic("setup::style_sheet".into()),
                    args: vec![sheet],
                },
                Ty::Unit,
                span,
            );
        };
        let segs: Vec<String> = path
            .segments
            .iter()
            .map(|s| s.ident.unraw().to_string())
            .collect();
        let shown = segs.join("::");
        let target = self
            .cx
            .res
            .resolve_segments(self.module, &segs, Ns::Value)
            .filter(|pr| pr.consumed == segs.len())
            .and_then(|pr| match pr.res {
                Res::Def(id) if matches!(self.cx.def(id).kind, DefKind::Fn | DefKind::RoleFn) => {
                    Some(id)
                }
                _ => None,
            });
        // An animation is registered by its motion component (`C::system()`),
        // which typed code may not declare; the code generator checks the
        // name against the module's descriptors.
        let Some(target) = target else {
            let module = self.cx.krate.path_of(self.module);
            let name = if module.is_empty() {
                shown.clone()
            } else {
                format!("{module}::{shown}")
            };
            let lowered = args
                .iter()
                .map(|a| self.untyped_installation_arg(a))
                .collect();
            return mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic(format!("setup::{kind}::{name}")),
                    args: lowered,
                },
                Ty::Unit,
                span,
            );
        };
        let params: Option<Vec<Ty>> = (self.cx.def(target).kind == DefKind::Fn).then(|| {
            self.cx
                .fn_sig(target, None)
                .params
                .into_iter()
                .filter(|t| !matches!(t, Ty::Extern(x) if x.desc.name == "Entity"))
                .collect()
        });
        let lowered = match params {
            Some(params) => {
                if params.len() != args.len() {
                    self.error(
                        codes::WRONG_ARG_COUNT,
                        span,
                        format!(
                            "`{shown}::{kind}` takes {} argument(s) but {} were supplied",
                            params.len(),
                            args.len()
                        ),
                    );
                    return err_expr(span);
                }
                let mut lowered = Vec::with_capacity(args.len());
                for (a, t) in args.iter().zip(&params) {
                    if let Some(model) = self.peeled_model(t) {
                        // A module-local model handle: any reference to the model.
                        let v = self.expr(a, None);
                        let found = self.shallow(&v.ty);
                        if self.peeled_model(&found) != Some(model) {
                            let (want, got) = (self.show(t), self.show(&found));
                            self.error(
                                codes::TYPE_MISMATCH,
                                v.span,
                                format!("mismatched types: expected `{want}`, found `{got}`"),
                            );
                        }
                        lowered.push(self.setup_model(model, v.span));
                    } else if let Ty::Model(expected_m) = t.peel_refs()
                        && expected_m.desc.is_host_singleton()
                    {
                        // A host singleton model is injected automatically via
                        // `CallableRef::ModelSingleton` and takes zero runtime setup slots.
                        let v = self.expr(a, None);
                        let found = self.shallow(&v.ty);
                        let matches_singleton = matches!(
                            found.peel_refs(),
                            Ty::Model(got_m)
                                if got_m.namespace == expected_m.namespace
                                    && got_m.desc.name == expected_m.desc.name
                        );
                        if !matches_singleton && !matches!(found, Ty::Error) {
                            let (want, got) = (self.show(t), self.show(&found));
                            self.error(
                                codes::TYPE_MISMATCH,
                                v.span,
                                format!("mismatched types: expected `{want}`, found `{got}`"),
                            );
                        }
                    } else {
                        lowered.push(self.expr_coerce(a, t));
                    }
                }
                lowered
            }
            None => args
                .iter()
                .map(|a| self.untyped_installation_arg(a))
                .collect(),
        };
        let name = self.cx.krate.path_of(target);
        mk(
            ExprKind::Call {
                callee: Callee::Intrinsic(format!("setup::{kind}::{name}")),
                args: lowered,
            },
            Ty::Unit,
            span,
        )
    }
}

impl FnCx<'_, '_> {
    /// A module model as an installer registers it: its handle, one slot (a
    /// reference to the model is none).
    fn setup_model(&self, model: crate::hir::DefId, span: Span) -> Expr {
        mk(
            ExprKind::Call {
                callee: Callee::Intrinsic(format!("setup::model::{}", model.0)),
                args: Vec::new(),
            },
            Ty::Int(IntTy::U32),
            span,
        )
    }

    /// An installation argument of a registration whose parameters typed
    /// code does not know.
    fn untyped_installation_arg(&mut self, a: &syn::Expr) -> Expr {
        let v = self.expr(a, None);
        let t = self.shallow(&v.ty);
        match self.peeled_model(&t) {
            Some(model) => self.setup_model(model, v.span),
            None => v,
        }
    }

    /// The model `t` refers to, through any references.
    fn peeled_model(&self, t: &Ty) -> Option<crate::hir::DefId> {
        match self.shallow(t) {
            Ty::Ref(_, inner) => self.peeled_model(&inner),
            Ty::Adt(id) if self.cx.def(id).attrs.model => Some(id),
            _ => None,
        }
    }
}
