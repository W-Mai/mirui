//! `format!` / `write!` lowering.
//!
//! Each placeholder becomes a call to a formatting intrinsic
//! `fmt::<type>(out: &mut String, value, fill: char, flags: u32, width: u32, precision: u32)`
//! whose body is the native formatter. `flags` packs: bits 0–1 alignment
//! (0 none, 1 `<`, 2 `^`, 3 `>`), bit 2 `+`, bit 3 `#`, bit 4 `0`, bits 5–7
//! kind (0 display, 1 `?`, 2 `x`, 3 `X`, 4 `b`, 5 `o`, 6 `e`, 7 `E`).
//! `width` / `precision` are `u32::MAX` when absent. User types format through
//! their `Debug` impl.

use proc_macro2::{Span as PSpan, TokenStream};
use syn::parse::Parser;

use super::expr::{FnCx, err_expr, mk};
use crate::diag::{Span, codes};
use crate::thir::*;

enum Piece {
    Lit(String),
    Arg { selector: Selector, spec: Spec },
}

enum Selector {
    Next,
    Index(usize),
    Name(String),
}

#[derive(Default)]
struct Spec {
    fill: char,
    flags: u32,
    width: Option<u32>,
    precision: Option<u32>,
    debug: bool,
}

fn parse_format(s: &str) -> Result<Vec<Piece>, String> {
    let mut out = Vec::new();
    let mut lit = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                lit.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                lit.push('}');
            }
            '}' => return Err("unmatched `}` in format string".into()),
            '{' => {
                if !lit.is_empty() {
                    out.push(Piece::Lit(std::mem::take(&mut lit)));
                }
                let mut inner = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(c) => inner.push(c),
                        None => return Err("unterminated `{` in format string".into()),
                    }
                }
                let (sel, spec) = match inner.split_once(':') {
                    Some((a, b)) => (a.trim().to_string(), b.to_string()),
                    None => (inner.trim().to_string(), String::new()),
                };
                let selector = if sel.is_empty() {
                    Selector::Next
                } else if let Ok(i) = sel.parse::<usize>() {
                    Selector::Index(i)
                } else {
                    Selector::Name(sel)
                };
                out.push(Piece::Arg {
                    selector,
                    spec: parse_spec(&spec)?,
                });
            }
            c => lit.push(c),
        }
    }
    if !lit.is_empty() {
        out.push(Piece::Lit(lit));
    }
    Ok(out)
}

fn parse_spec(s: &str) -> Result<Spec, String> {
    let mut spec = Spec {
        fill: ' ',
        ..Default::default()
    };
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    let align_of = |c: char| match c {
        '<' => Some(1),
        '^' => Some(2),
        '>' => Some(3),
        _ => None,
    };
    if cs.len() >= 2 && align_of(cs[1]).is_some() {
        spec.fill = cs[0];
        spec.flags |= align_of(cs[1]).unwrap();
        i = 2;
    } else if !cs.is_empty() && align_of(cs[0]).is_some() {
        spec.flags |= align_of(cs[0]).unwrap();
        i = 1;
    }
    if i < cs.len() && cs[i] == '+' {
        spec.flags |= 1 << 2;
        i += 1;
    }
    if i < cs.len() && cs[i] == '-' {
        i += 1;
    }
    if i < cs.len() && cs[i] == '#' {
        spec.flags |= 1 << 3;
        i += 1;
    }
    if i < cs.len() && cs[i] == '0' {
        spec.flags |= 1 << 4;
        i += 1;
    }
    let mut num = String::new();
    while i < cs.len() && cs[i].is_ascii_digit() {
        num.push(cs[i]);
        i += 1;
    }
    if i < cs.len() && cs[i] == '$' {
        return Err("width taken from an argument (`{:w$}`) is not supported".into());
    }
    if !num.is_empty() {
        spec.width = num.parse().ok();
    }
    if i < cs.len() && cs[i] == '.' {
        i += 1;
        let mut p = String::new();
        while i < cs.len() && cs[i].is_ascii_digit() {
            p.push(cs[i]);
            i += 1;
        }
        if i < cs.len() && (cs[i] == '*' || cs[i] == '$') {
            return Err("precision taken from an argument is not supported".into());
        }
        spec.precision = p.parse().ok();
    }
    let kind: String = cs[i..].iter().collect();
    let k = match kind.as_str() {
        "" => 0,
        "?" => {
            spec.debug = true;
            1
        }
        "x" => 2,
        "X" => 3,
        "b" => 4,
        "o" => 5,
        "e" => 6,
        "E" => 7,
        "x?" | "X?" | "#?" => {
            spec.debug = true;
            1
        }
        other => return Err(format!("unsupported format trait `{other}`")),
    };
    spec.flags |= k << 5;
    Ok(spec)
}

impl FnCx<'_, '_> {
    /// Lower `format!(..)` (returns `String`) or the formatting part of
    /// `write!(dst, ..)` (`dst` is `&mut String`; returns `()`).
    pub fn format_macro(
        &mut self,
        tokens: &TokenStream,
        dst: Option<(Expr, bool)>,
        span: Span,
    ) -> Expr {
        let parsed = (|input: syn::parse::ParseStream| {
            let fmt: syn::LitStr = input.parse()?;
            let mut args: Vec<(Option<String>, syn::Expr)> = Vec::new();
            while input.peek(syn::Token![,]) {
                input.parse::<syn::Token![,]>()?;
                if input.is_empty() {
                    break;
                }
                if input.peek(syn::Ident)
                    && input.peek2(syn::Token![=])
                    && !input.peek2(syn::Token![==])
                {
                    let name: syn::Ident = input.parse()?;
                    input.parse::<syn::Token![=]>()?;
                    let e: syn::Expr = input.parse()?;
                    args.push((Some(name.to_string()), e));
                } else {
                    args.push((None, input.parse()?));
                }
            }
            Ok((fmt, args))
        })
        .parse2(tokens.clone());
        let Ok((fmt, args)) = parsed else {
            self.error(
                codes::MACRO_EXPANSION,
                span,
                "the first argument must be a string literal",
            );
            return err_expr(span);
        };
        let mut text = fmt.value();
        let newline = dst.as_ref().is_some_and(|(_, nl)| *nl);
        if newline {
            text.push('\n');
        }
        let pieces = match parse_format(&text) {
            Ok(p) => p,
            Err(msg) => {
                self.error(codes::MACRO_EXPANSION, span, msg);
                return err_expr(span);
            }
        };
        // Evaluate arguments once, in order.
        self.scopes.push(Vec::new());
        let mut stmts = Vec::new();
        let mut arg_locals = Vec::new();
        for (name, e) in &args {
            let v = self.format_arg(e);
            let id = self.fresh_ident("fmtarg");
            let (s, local) = self.temp_stmt(&id, v, false);
            stmts.push(s);
            arg_locals.push((name.clone(), local));
        }
        let string_ref = Ty::Ref(true, Box::new(Ty::String));
        let (out_local, result_local) = match dst {
            Some((d, _)) => {
                let id = self.fresh_ident("out");
                let (s, l) = self.temp_stmt(&id, d, false);
                stmts.push(s);
                (l, None)
            }
            None => {
                let sid = self.fresh_ident("s");
                let new = mk(
                    ExprKind::Call {
                        callee: Callee::Intrinsic("String::new".into()),
                        args: Vec::new(),
                    },
                    Ty::String,
                    span,
                );
                let (s, l) = self.temp_stmt(&sid, new, true);
                stmts.push(s);
                let r = mk(ExprKind::Local(l), Ty::String, span);
                let r = mk(ExprKind::Ref(true, Box::new(r)), string_ref.clone(), span);
                let oid = self.fresh_ident("out");
                let (s2, ol) = self.temp_stmt(&oid, r, false);
                stmts.push(s2);
                (ol, Some(l))
            }
        };
        let mut next = 0usize;
        for piece in pieces {
            match piece {
                Piece::Lit(s) => {
                    let out = mk(ExprKind::Local(out_local), string_ref.clone(), span);
                    let lit = mk(
                        ExprKind::Lit(Lit::Str(s)),
                        Ty::Ref(false, Box::new(Ty::Str)),
                        span,
                    );
                    stmts.push(Stmt::Expr(mk(
                        ExprKind::Call {
                            callee: Callee::Intrinsic("String::push_str".into()),
                            args: vec![out, lit],
                        },
                        Ty::Unit,
                        span,
                    )));
                }
                Piece::Arg { selector, spec } => {
                    let value = match selector {
                        Selector::Next => {
                            let l = arg_locals.get(next).map(|(_, l)| *l);
                            next += 1;
                            l.map(|l| {
                                mk(
                                    ExprKind::Local(l),
                                    self.locals[l.0 as usize].ty.clone(),
                                    span,
                                )
                            })
                        }
                        Selector::Index(i) => arg_locals.get(i).map(|(_, l)| {
                            mk(
                                ExprKind::Local(*l),
                                self.locals[l.0 as usize].ty.clone(),
                                span,
                            )
                        }),
                        Selector::Name(n) => match arg_locals
                            .iter()
                            .find(|(name, _)| name.as_deref() == Some(n.as_str()))
                        {
                            Some((_, l)) => Some(mk(
                                ExprKind::Local(*l),
                                self.locals[l.0 as usize].ty.clone(),
                                span,
                            )),
                            None => {
                                // Implicit capture `{x}`.
                                let path: syn::Expr = match syn::parse_str::<syn::Expr>(&n) {
                                    Ok(p) => p,
                                    Err(_) => {
                                        self.error(
                                            codes::MACRO_EXPANSION,
                                            span,
                                            format!("invalid argument name `{n}`"),
                                        );
                                        continue;
                                    }
                                };
                                Some(self.format_arg(&path))
                            }
                        },
                    };
                    let Some(value) = value else {
                        self.error(
                            codes::MACRO_EXPANSION,
                            span,
                            "format string references a missing argument",
                        );
                        continue;
                    };
                    let out = mk(ExprKind::Local(out_local), string_ref.clone(), span);
                    let call = self.fmt_value(out, value, &spec, span);
                    stmts.push(Stmt::Expr(call));
                }
            }
        }
        self.scopes.pop();
        let (tail, ty) = match result_local {
            Some(l) => (
                Some(Box::new(mk(ExprKind::Local(l), Ty::String, span))),
                Ty::String,
            ),
            None => (None, Ty::Unit),
        };
        mk(ExprKind::Block(Block { stmts, tail }), ty, span)
    }

    /// Lower one `format!` / `write!` argument: borrow a non-`Copy` place
    /// (such as a `String` local or `prop!(String)`) so formatting does not
    /// move it, while keeping `Copy` values and non-borrowable places (like
    /// query-row fields) by value.
    fn format_arg(&mut self, e: &syn::Expr) -> Expr {
        let v = self.expr(e, None);
        let t = self.shallow(&v.ty);
        if !self.cx.is_copy(&t) && is_borrowable_place(&v) {
            let span = v.span;
            return mk(
                ExprKind::Ref(false, Box::new(v)),
                Ty::Ref(false, Box::new(t)),
                span,
            );
        }
        v
    }

    /// A described type's own `Debug` / `Display`: its `fmt(&self, fill,
    /// flags, width, precision) -> String` formats with the placeholder's
    /// spec (padding included) and the result is appended.
    fn described_fmt(
        &mut self,
        x: &crate::thir::ty::ExternTy,
        out: Expr,
        value: Expr,
        spec: &Spec,
        span: Span,
    ) -> Option<Expr> {
        use mirui_schema::api::{CallableRef, TyRef};
        let trait_name = if spec.debug { "Debug" } else { "Display" };
        let entry = self
            .cx
            .catalog
            .find_callable(x.namespace, &mut |c| match c {
                CallableRef::Method { owner, item } => {
                    owner.trait_name == Some(trait_name)
                        && item.name == "fmt"
                        && matches!(&owner.self_ty, TyRef::Named(p) if p.name == x.desc.name)
                }
                _ => false,
            })?;
        let u32t = Ty::Int(IntTy::U32);
        let lit = |v: i128| mk(ExprKind::Lit(Lit::Int(v)), u32t.clone(), span);
        let recv_ty = Ty::Ref(false, Box::new(value.ty.clone()));
        let text = mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace: entry.namespace,
                    id: entry.id.unwrap_or(0),
                    item: entry.item,
                },
                args: vec![
                    mk(ExprKind::Ref(false, Box::new(value)), recv_ty, span),
                    mk(ExprKind::Lit(Lit::Char(spec.fill)), Ty::Char, span),
                    lit(spec.flags as i128),
                    lit(spec.width.map(|w| w as i128).unwrap_or(u32::MAX as i128)),
                    lit(spec
                        .precision
                        .map(|w| w as i128)
                        .unwrap_or(u32::MAX as i128)),
                ],
            },
            Ty::String,
            span,
        );
        let text = self.as_str_ref(text);
        Some(mk(
            ExprKind::Call {
                callee: Callee::Intrinsic("String::push_str".into()),
                args: vec![out, text],
            },
            Ty::Unit,
            span,
        ))
    }

    fn fmt_value(&mut self, out: Expr, value: Expr, spec: &Spec, span: Span) -> Expr {
        let value = self.place_auto_deref(value);
        let t = self.shallow(&value.ty);
        let prim = match &t {
            Ty::Int(i) => Some(i.name().to_string()),
            Ty::Float(f) => Some(f.name().to_string()),
            Ty::Bool => Some("bool".into()),
            Ty::Char => Some("char".into()),
            Ty::Str | Ty::String => Some("str".into()),
            Ty::Extern(x) if super::expr::is_fixed(x) => Some("Fixed".into()),
            Ty::Infer(_) if self.vars.is_int_var(&t) => {
                self.vars.unify(&t, &Ty::Int(IntTy::I32));
                Some("i32".into())
            }
            Ty::Infer(_) if self.vars.is_float_var(&t) => {
                self.vars.unify(&t, &Ty::Float(FloatTy::F64));
                Some("f64".into())
            }
            _ => None,
        };
        if let Some(mut name) = prim {
            let mut value = if matches!(t, Ty::Str | Ty::String) {
                self.as_str_ref(value)
            } else {
                value
            };
            // Narrow integers are formatted through their 32-bit counterpart.
            // `x`, `X`, `b` and `o` show a signed value's own bits, so a
            // narrow signed one is first reinterpreted as unsigned.
            if let Ty::Int(k) = self.shallow(&value.ty)
                && (k.bits() < 32 || matches!(k, IntTy::Usize | IntTy::Isize))
            {
                let radix = matches!(spec.flags >> 5, 2..=5);
                let bits = match k {
                    IntTy::I8 if radix => Some(IntTy::U8),
                    IntTy::I16 if radix => Some(IntTy::U16),
                    _ => None,
                };
                if let Some(bits) = bits {
                    value = mk(ExprKind::Cast(Box::new(value)), Ty::Int(bits), span);
                }
                let wide = if k.signed() && bits.is_none() {
                    IntTy::I32
                } else {
                    IntTy::U32
                };
                name = wide.name().to_string();
                value = mk(ExprKind::Cast(Box::new(value)), Ty::Int(wide), span);
            }
            let u32t = Ty::Int(IntTy::U32);
            let lit = |v: i128| mk(ExprKind::Lit(Lit::Int(v)), u32t.clone(), span);
            return mk(
                ExprKind::Call {
                    callee: Callee::Intrinsic(format!("fmt::{name}")),
                    args: vec![
                        out,
                        value,
                        mk(ExprKind::Lit(Lit::Char(spec.fill)), Ty::Char, span),
                        lit(spec.flags as i128),
                        lit(spec.width.map(|w| w as i128).unwrap_or(u32::MAX as i128)),
                        lit(spec
                            .precision
                            .map(|w| w as i128)
                            .unwrap_or(u32::MAX as i128)),
                    ],
                },
                Ty::Unit,
                span,
            );
        }
        if let Ty::Extern(x) = &t
            && let Some(call) = self.described_fmt(x, out.clone(), value.clone(), spec, span)
        {
            return call;
        }
        // A module type's `Debug` / `Display` impl writes into a
        // `Formatter` carrying the placeholder's options; as in Rust, the
        // impl itself decides whether to pad.
        if let Ty::Adt(_) | Ty::Opaque(_) = &t {
            let lang = if spec.debug { "Debug" } else { "Display" };
            if self.cx.implements(&t, lang) {
                let sp = PSpan::call_site();
                let o = self.fresh_ident("fmtout");
                let v = self.fresh_ident("fmtval");
                let tr = quote::format_ident!("{lang}");
                let fill = proc_macro2::Literal::character(spec.fill);
                let flags = spec.flags;
                let width = spec.width.unwrap_or(u32::MAX);
                let precision = spec.precision.unwrap_or(u32::MAX);
                let v_ref = mk(
                    ExprKind::Ref(false, Box::new(value)),
                    Ty::Ref(false, Box::new(t.clone())),
                    span,
                );
                let body: syn::Expr = syn::parse_quote_spanned!(sp=> {
                    let mut f = Formatter::__new(#fill, #flags, #width, #precision);
                    let _ = #tr::fmt(#v, &mut f);
                    #o.push_str(&f.__take());
                });
                return self.with_bindings(
                    vec![(o, out, false), (v, v_ref, false)],
                    &body,
                    Some(&Ty::Unit),
                    span,
                );
            }
        }
        if t.contains_error() {
            return err_expr(span);
        }
        if !spec.debug {
            let shown = self.show(&t);
            self.error(
                codes::BAD_OPERANDS,
                span,
                format!("`{shown}` cannot be formatted with `{{}}`; implement `Display`, or use `{{:?}}` with `#[derive(Debug)]`"),
            );
            return err_expr(span);
        }
        // Debug of composite values, written in the language itself.
        let sp = PSpan::call_site();
        let o = self.fresh_ident("dbgout");
        let v = self.fresh_ident("dbgval");
        let body: syn::Expr = match &t {
            Ty::Adt(_) | Ty::Generic(..) | Ty::Opaque(_) => {
                if self.cx.trait_item(&t, "fmt_debug").is_none() {
                    let shown = self.show(&t);
                    self.error(
                        codes::BAD_OPERANDS,
                        span,
                        format!("`{shown}` does not implement `Debug`; add `#[derive(Debug)]`"),
                    );
                    return err_expr(span);
                }
                syn::parse_quote_spanned!(sp=> Debug::fmt_debug(#v, #o))
            }
            Ty::Option(_) => syn::parse_quote_spanned!(sp=> match #v {
                Some(x) => { #o.push_str("Some("); let _ = write!(#o, "{:?}", x); #o.push_str(")"); }
                None => #o.push_str("None"),
            }),
            Ty::Result(..) => syn::parse_quote_spanned!(sp=> match #v {
                Ok(x) => { #o.push_str("Ok("); let _ = write!(#o, "{:?}", x); #o.push_str(")"); }
                Err(x) => { #o.push_str("Err("); let _ = write!(#o, "{:?}", x); #o.push_str(")"); }
            }),
            Ty::Tuple(ts) => {
                let idx: Vec<syn::Index> = (0..ts.len()).map(syn::Index::from).collect();
                let seps: Vec<&str> = (0..ts.len())
                    .map(|i| if i == 0 { "" } else { ", " })
                    .collect();
                let close = if ts.len() == 1 { ",)" } else { ")" };
                syn::parse_quote_spanned!(sp=> {
                    #o.push_str("(");
                    #( #o.push_str(#seps); let _ = write!(#o, "{:?}", #v.#idx); )*
                    #o.push_str(#close);
                })
            }
            Ty::Array(..) | Ty::Vec(_) | Ty::Slice(_) | Ty::Cow(_) => {
                syn::parse_quote_spanned!(sp=> {
                    #o.push_str("[");
                    let mut i = 0usize;
                    while i < #v.len() {
                        if i > 0 { #o.push_str(", "); }
                        let _ = write!(#o, "{:?}", #v[i]);
                        i += 1;
                    }
                    #o.push_str("]");
                })
            }
            Ty::Unit => syn::parse_quote_spanned!(sp=> #o.push_str("()")),
            _ => {
                let shown = self.show(&t);
                self.error(
                    codes::BAD_OPERANDS,
                    span,
                    format!("`{shown}` cannot be formatted"),
                );
                return err_expr(span);
            }
        };
        let v_ref = mk(
            ExprKind::Ref(false, Box::new(value)),
            Ty::Ref(false, Box::new(t.clone())),
            span,
        );
        self.with_bindings(
            vec![(o, out, false), (v, v_ref, false)],
            &body,
            Some(&Ty::Unit),
            span,
        )
    }
}

fn is_borrowable_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Local(_) | ExprKind::Static(_) => true,
        ExprKind::Field(base, _) | ExprKind::Index(base, _) | ExprKind::Deref(base) => {
            is_borrowable_place(base)
        }
        _ => false,
    }
}
