//! `for` loops and iterator chains, expanded into plain loops.
//!
//! A chain is `source.adapter(..)...terminal(..)` (or the iterable of a
//! `for`). Closures are inlined; no iterator value ever exists at run time.
//! The expansion is written as ordinary syntax and lowered by the type
//! checker, so it follows exactly the same typing rules as user code.

use proc_macro2::{Span as PSpan, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::spanned::Spanned;

use super::builtin::inline_call;
use super::expr::{FnCx, err_expr};
use crate::diag::{Diagnostic, Span, codes};
use crate::thir::*;

pub(super) const SOURCES: &[&str] = &[
    "iter",
    "iter_mut",
    "into_iter",
    "entries",
    "values",
    "chars",
    "bytes",
    "char_indices",
    "split",
    "drain",
    "windows",
    "chunks",
];
pub(super) const ADAPTERS: &[&str] = &[
    "map",
    "filter",
    "filter_map",
    "flat_map",
    "flatten",
    "enumerate",
    "zip",
    "rev",
    "take",
    "skip",
    "chain",
    "copied",
    "cloned",
    "step_by",
    "take_while",
    "skip_while",
    "inspect",
    "map_while",
];
pub(super) const TERMINALS: &[&str] = &[
    "for_each",
    "count",
    "sum",
    "product",
    "min",
    "max",
    "min_by_key",
    "max_by_key",
    "min_by",
    "max_by",
    "fold",
    "any",
    "all",
    "find",
    "find_map",
    "position",
    "collect",
    "last",
    "nth",
];

pub(super) struct Call<'e> {
    pub(super) name: String,
    pub(super) args: Vec<&'e syn::Expr>,
    pub(super) turbofish: Option<&'e syn::AngleBracketedGenericArguments>,
    pub(super) span: PSpan,
}

#[allow(clippy::large_enum_variant)]
pub(super) enum SourceKind {
    /// `a..b` / `a..=b`.
    Range {
        start: syn::Expr,
        /// `None` for `a..` (unbounded).
        end: Option<syn::Expr>,
        inclusive: bool,
    },
    /// Elements by reference (`iter()`, `&arr`), `mutable` for `iter_mut()`.
    SeqRef {
        mutable: bool,
    },
    /// Elements by value (`into_iter()` on an owned array or `Vec`).
    SeqVal,
    /// `ModelList::entries()` / `ModelMap::entries()` yielding `(ModelItemId, &Item)`.
    Entries,
    /// `ModelMap::values()` / `ModelSet::values()` yielding `&Item` / `K`.
    Values,
    /// `slice.windows(size)` yielding `&[T]` windows.
    Windows(syn::Expr),
    /// `slice.chunks(size)` yielding `&[T]` chunks.
    Chunks(syn::Expr),
    /// `str::split(pat)` with a `char` or `&str` pattern.
    Split(syn::Expr),
    /// `Vec::drain(range)` on the base, with these arguments: the drained
    /// elements by value, moved out where they lie; the range is removed
    /// when the chain ends, however it ends.
    Drain(Vec<syn::Expr>),
    /// A kept `drain`: the base is `(&mut Vec<T>, start, end)`, the range
    /// already checked.
    DrainParts,
    Chars,
    CharIndices,
    Bytes,
}

struct Source<'e> {
    kind: SourceKind,
    base: Option<&'e syn::Expr>,
    rev: bool,
}

/// One segment of a chain: a source and its own adapters (before `chain`).
struct Segment<'e> {
    source: Source<'e>,
    stages: Vec<Call<'e>>,
}

struct Plan<'e> {
    segments: Vec<Segment<'e>>,
    /// Adapters after the last `chain`.
    stages: Vec<Call<'e>>,
    /// Iterator values the chain consumes, bound before it runs.
    bound: Vec<(proc_macro2::Ident, Expr)>,
}

fn peel(e: &syn::Expr) -> &syn::Expr {
    match e {
        syn::Expr::Paren(p) => peel(&p.expr),
        syn::Expr::Group(g) => peel(&g.expr),
        other => other,
    }
}

fn is_source_call(name: &str, argc: usize) -> bool {
    if matches!(name, "windows" | "chunks") {
        argc == 1
    } else {
        SOURCES.contains(&name)
    }
}

/// Split `e` into base and the method calls applied to it (innermost first),
/// stopping at the first call that is not an iterator source or adapter.
pub(super) fn split_chain(e: &syn::Expr) -> (&syn::Expr, Vec<Call<'_>>) {
    let mut calls = Vec::new();
    let mut cur = peel(e);
    while let syn::Expr::MethodCall(m) = cur {
        let name = m.method.unraw().to_string();
        let argc = m.args.len();
        if !is_source_call(&name, argc) && !ADAPTERS.contains(&name.as_str()) {
            break;
        }
        calls.push(Call {
            name,
            args: m.args.iter().collect(),
            turbofish: m.turbofish.as_ref(),
            span: m.method.span(),
        });
        cur = peel(&m.receiver);
        if is_source_call(&calls.last().expect("call").name, argc) {
            break;
        }
    }
    calls.reverse();
    (cur, calls)
}

impl FnCx<'_, '_> {
    /// Parse `e` as an iterable: a range, a source call chain, or (for `for`)
    /// a plain array / slice / `Vec` value.
    fn plan<'e>(
        &mut self,
        e: &'e syn::Expr,
        allow_value: bool,
        span: Span,
    ) -> Option<Result<Plan<'e>, ()>> {
        let (base, calls) = split_chain(e);
        let mut calls = calls.into_iter().peekable();
        let first_is_source = calls
            .peek()
            .is_some_and(|c| is_source_call(&c.name, c.args.len()));
        let mut bound = Vec::new();
        let mut prefix: Vec<Call<'e>> = Vec::new();
        let shaped = if first_is_source {
            None
        } else {
            self.shaped_base(base)
        };
        let source = if let Some(r) = shaped {
            let v = match r {
                Ok((v, shape)) => {
                    self.tmp += 1;
                    let sp = base.span();
                    let name = format_ident!("__mir_iv{}", self.tmp, span = sp);
                    let acc: syn::Expr = syn::parse_quote_spanned!(sp=> #name);
                    let (kind, b, rev, stages) = self.shape_parts(&shape, &acc, sp);
                    bound.push((name, v));
                    prefix = stages;
                    Ok(Source {
                        kind,
                        base: Some(b),
                        rev,
                    })
                }
                Err(v) => Err(v),
            };
            match v {
                Ok(src) => src,
                // Not an iterator value after all: a plain value for `for`.
                Err(v) if allow_value && calls.peek().is_none() => {
                    self.tmp += 1;
                    let sp = base.span();
                    let name = format_ident!("__mir_iv{}", self.tmp, span = sp);
                    let acc: &'static syn::Expr =
                        Box::leak(Box::new(syn::parse_quote_spanned!(sp=> #name)));
                    bound.push((name, v));
                    Source {
                        kind: SourceKind::SeqVal,
                        base: Some(acc),
                        rev: false,
                    }
                }
                Err(v) => {
                    if !v.ty.contains_error() {
                        self.error(
                            codes::UNSUPPORTED_ITER_ADAPTER,
                            span,
                            "this value is not an iterator",
                        );
                    }
                    return Some(Err(()));
                }
            }
        } else if first_is_source {
            let c = calls.next().expect("source");
            let kind = match c.name.as_str() {
                "iter" => SourceKind::SeqRef { mutable: false },
                "iter_mut" => SourceKind::SeqRef { mutable: true },
                "into_iter" => SourceKind::SeqVal,
                "entries" => SourceKind::Entries,
                "values" => SourceKind::Values,
                "chars" => SourceKind::Chars,
                "char_indices" => SourceKind::CharIndices,
                "split" => {
                    let [pat] = c.args.as_slice() else {
                        self.error(
                            codes::WRONG_ARG_COUNT,
                            span,
                            "`split` takes 1 argument (the pattern)",
                        );
                        return Some(Err(()));
                    };
                    SourceKind::Split((*pat).clone())
                }
                "drain" => SourceKind::Drain(c.args.iter().map(|a| (*a).clone()).collect()),
                "windows" => {
                    let [size] = c.args.as_slice() else {
                        self.error(
                            codes::WRONG_ARG_COUNT,
                            span,
                            "`windows` takes 1 argument (the window size)",
                        );
                        return Some(Err(()));
                    };
                    SourceKind::Windows((*size).clone())
                }
                "chunks" => {
                    let [size] = c.args.as_slice() else {
                        self.error(
                            codes::WRONG_ARG_COUNT,
                            span,
                            "`chunks` takes 1 argument (the chunk size)",
                        );
                        return Some(Err(()));
                    };
                    SourceKind::Chunks((*size).clone())
                }
                _ => SourceKind::Bytes,
            };
            Source {
                kind,
                base: Some(base),
                rev: false,
            }
        } else if let syn::Expr::Range(r) = base {
            let Some(start) = &r.start else {
                self.error(
                    codes::UNSUPPORTED_ITER_ADAPTER,
                    span,
                    "`..end` is not an iterator; write `0..end`",
                );
                return Some(Err(()));
            };
            let end = r.end.as_deref().cloned();
            Source {
                kind: SourceKind::Range {
                    start: (**start).clone(),
                    end,
                    inclusive: matches!(r.limits, syn::RangeLimits::Closed(_)),
                },
                base: None,
                rev: false,
            }
        } else if allow_value && calls.peek().is_none() {
            Source {
                kind: SourceKind::SeqVal,
                base: Some(base),
                rev: false,
            }
        } else {
            return None;
        };
        let mut segments = vec![Segment {
            source,
            stages: prefix,
        }];
        let mut downstream: Vec<Call<'e>> = Vec::new();
        let mut chained = false;
        let mut first = true;
        for c in calls {
            if c.name == "rev" {
                let seg = segments.last_mut().expect("segment");
                if !first || chained || !seg.stages.is_empty() {
                    self.push_diag(Diagnostic::error(
                        codes::UNSUPPORTED_ITER_ADAPTER,
                        span,
                        "`.rev()` is only supported directly after the iterator source",
                    ));
                    return Some(Err(()));
                }
                seg.source.rev = true;
                first = false;
                continue;
            }
            first = false;
            if c.name == "chain" {
                let Some(other) = c.args.first().copied() else {
                    return Some(Err(()));
                };
                match self.plan(other, true, span) {
                    Some(Ok(p)) if p.stages.is_empty() || p.segments.len() == 1 => {
                        bound.extend(p.bound);
                        // Segments of the other chain keep their own stages.
                        for mut s in p.segments {
                            if !p.stages.is_empty() {
                                s.stages.extend(p.stages.iter().map(|c| Call {
                                    name: c.name.clone(),
                                    args: c.args.clone(),
                                    turbofish: c.turbofish,
                                    span: c.span,
                                }));
                            }
                            segments.push(s);
                        }
                        // Stages seen so far belong to the first segment(s).
                        let first_stages = std::mem::take(&mut downstream);
                        if !chained {
                            segments[0].stages.extend(first_stages);
                        } else {
                            downstream = first_stages;
                        }
                        chained = true;
                        continue;
                    }
                    Some(Err(())) => return Some(Err(())),
                    _ => {
                        self.error(codes::UNSUPPORTED_ITER_ADAPTER, span, "the argument of `.chain()` must be an iterator over a range, array, slice or `Vec`");
                        return Some(Err(()));
                    }
                }
            }
            downstream.push(c);
        }
        if !chained {
            segments[0].stages.extend(std::mem::take(&mut downstream));
        }
        Some(Ok(Plan {
            segments,
            stages: downstream,
            bound,
        }))
    }

    /// `recv.adapters().terminal(..)` → loop. `None` when `m` is not an iterator chain.
    pub fn try_iterator_chain(
        &mut self,
        m: &syn::ExprMethodCall,
        expected: Option<&Ty>,
    ) -> Option<Expr> {
        let name = m.method.unraw().to_string();
        if !TERMINALS.contains(&name.as_str()) {
            // A bare adapter / source that is never consumed.
            if ADAPTERS.contains(&name.as_str())
                && matches!(split_chain(&syn::Expr::MethodCall(m.clone())).1.first(), Some(c) if SOURCES.contains(&c.name.as_str()))
            {
                let span = self.span(m);
                self.error(
                    codes::UNBOUNDED_ITERATOR,
                    span,
                    "an iterator chain over this source must be consumed in `for` or a terminal such as `.sum()` or `.collect()`",
                );
                return Some(err_expr(span));
            }
            return None;
        }
        let span = self.span(m);
        let plan = match self.plan(&m.receiver, false, span)? {
            Ok(p) => p,
            Err(()) => return Some(err_expr(span)),
        };
        let terminal = Call {
            name,
            args: m.args.iter().collect(),
            turbofish: m.turbofish.as_ref(),
            span: m.method.span(),
        };
        Some(self.expand(plan, Sink::Terminal(terminal), expected, span, m.span()))
    }

    pub fn for_loop(&mut self, f: &syn::ExprForLoop) -> Expr {
        if let Some(e) = self.query_loop(f) {
            return e;
        }
        let span = self.span(f);
        let plan = match self.plan(&f.expr, true, span) {
            Some(Ok(p)) => p,
            Some(Err(())) => return err_expr(span),
            None => {
                self.error(
                    codes::UNSUPPORTED_ITER_ADAPTER,
                    self.span(&f.expr),
                    "`for` iterates over ranges, arrays, slices, `Vec`, `Option`, string `chars()` / `bytes()` and chains of supported adapters",
                );
                return err_expr(span);
            }
        };
        let label = f.label.as_ref().map(|l| l.name.ident.unraw().to_string());
        let sink = Sink::For {
            pat: &f.pat,
            body: &f.body,
            label,
        };
        self.expand(plan, sink, Some(&Ty::Unit), span, f.span())
    }

    /// [`Self::expand_inner`] after binding the iterator values the chain
    /// consumes, in Rust's order: before the terminal's arguments.
    fn expand(
        &mut self,
        mut plan: Plan<'_>,
        sink: Sink<'_>,
        expected: Option<&Ty>,
        span: Span,
        sp: PSpan,
    ) -> Expr {
        let saved = std::mem::take(&mut self.iv_stmts);
        for (n, v) in std::mem::take(&mut plan.bound) {
            let (s, _) = self.temp_stmt(&n, v, true);
            self.iv_stmts.push(s);
        }
        let value = self.expand_inner(plan, sink, expected, span, sp);
        let stmts = std::mem::replace(&mut self.iv_stmts, saved);
        if stmts.is_empty() {
            return value;
        }
        let ty = value.ty.clone();
        super::expr::mk(
            ExprKind::Block(Block {
                stmts,
                tail: Some(Box::new(value)),
            }),
            ty,
            span,
        )
    }

    fn expand_inner(
        &mut self,
        plan: Plan<'_>,
        sink: Sink<'_>,
        expected: Option<&Ty>,
        span: Span,
        sp: PSpan,
    ) -> Expr {
        self.tmp += 1;
        let id = self.tmp;
        let done = syn::Lifetime::new(&format!("'__mir_done{id}"), sp);
        let outer_post = std::mem::take(&mut self.iter_post);
        let value = self.expand_tokens(plan, sink, expected, span, sp, id, &done);
        self.iter_post = outer_post;
        value
    }

    #[allow(clippy::too_many_arguments)]
    fn expand_tokens(
        &mut self,
        plan: Plan<'_>,
        sink: Sink<'_>,
        expected: Option<&Ty>,
        span: Span,
        sp: PSpan,
        id: u32,
        done: &syn::Lifetime,
    ) -> Expr {
        let done = done.clone();
        // Iterator values first: Rust evaluates the receiver chain before
        // the terminal's arguments.
        let mut bindings: Vec<(proc_macro2::Ident, Expr, bool)> = Vec::new();
        let mut pre = TokenStream::new();

        // Terminal state.
        let res = format_ident!("__mir_res{}", id, span = sp);
        let (init, result, sink_tokens): (
            Option<TokenStream>,
            TokenStream,
            Box<dyn Fn(&TokenStream, &syn::Lifetime) -> Result<TokenStream, String>>,
        ) = match self.terminal_parts(&sink, &res, &done, expected, sp, &mut bindings, &mut pre) {
            Ok(x) => x,
            Err(msg) if msg == COLLECT_ANNOTATION => {
                self.push_diag(
                    Diagnostic::error(codes::TYPE_ANNOTATIONS_NEEDED, span, msg).help(
                        "give the collection's type: `let v: Vec<_> = ...collect();` or `.collect::<Vec<_>>()`",
                    ),
                );
                return err_expr(span);
            }
            Err(msg) => {
                self.error(codes::UNSUPPORTED_ITER_ADAPTER, span, msg);
                return err_expr(span);
            }
        };
        if let Some(init) = init {
            pre.extend(quote_spanned!(sp=> let mut #res = #init;));
        }

        // Downstream stage state (shared by all segments).
        let mut global_pre = TokenStream::new();
        let global = match self.stage_state(
            &plan.stages,
            id,
            1000,
            sp,
            &done,
            &mut global_pre,
            &mut bindings,
        ) {
            Ok(s) => s,
            Err(msg) => {
                self.error(codes::UNSUPPORTED_ITER_ADAPTER, span, msg);
                return err_expr(span);
            }
        };
        pre.extend(global_pre);

        let mut loops = TokenStream::new();
        for (si, seg) in plan.segments.iter().enumerate() {
            let seg_label = syn::Lifetime::new(&format!("'__mir_seg{id}_{si}"), sp);
            let mut seg_pre = TokenStream::new();
            let (head, elem) = match self.source_tokens(
                &seg.source,
                id,
                si,
                sp,
                &seg_label,
                &mut seg_pre,
                &mut bindings,
            ) {
                Ok(x) => x,
                Err(msg) => {
                    self.error(codes::UNSUPPORTED_ITER_ADAPTER, span, msg);
                    return err_expr(span);
                }
            };
            let local = match self.stage_state(
                &seg.stages,
                id,
                si * 100,
                sp,
                &seg_label,
                &mut seg_pre,
                &mut bindings,
            ) {
                Ok(s) => s,
                Err(msg) => {
                    self.error(codes::UNSUPPORTED_ITER_ADAPTER, span, msg);
                    return err_expr(span);
                }
            };
            pre.extend(seg_pre);
            let mut checks = TokenStream::new();
            let mut body = TokenStream::new();
            let mut cur = elem;
            for (stages, states, exit) in [
                (&seg.stages, &local, &seg_label),
                (&plan.stages, &global, &done),
            ] {
                for (k, (stage, state)) in stages.iter().zip(states.iter()).enumerate() {
                    let next = format_ident!(
                        "__mir_e{}_{}_{}",
                        id,
                        si,
                        body.to_string().len() + k,
                        span = sp
                    );
                    match self.stage_tokens(
                        stage,
                        &state.0,
                        state.1.as_ref(),
                        &cur,
                        &next,
                        &seg_label,
                        exit,
                        sp,
                        &mut checks,
                    ) {
                        Ok(t) => body.extend(t),
                        Err(msg) => {
                            self.error(codes::UNSUPPORTED_ITER_ADAPTER, span, msg);
                            return err_expr(span);
                        }
                    }
                    cur = quote!(#next);
                }
            }
            let sink_body = match sink_tokens(&cur, &seg_label) {
                Ok(t) => t,
                Err(msg) => {
                    self.error(codes::UNSUPPORTED_ITER_ADAPTER, span, msg);
                    return err_expr(span);
                }
            };
            loops.extend(quote_spanned!(sp=>
                #seg_label: loop {
                    #checks
                    #head
                    #body
                    #sink_body
                }
            ));
        }
        let post = std::mem::take(&mut self.iter_post);
        let tokens = quote_spanned!(sp=> {
            #pre
            #done: loop {
                #loops
                break #done;
            }
            #post
            #result
        });
        let parsed: syn::Expr = match syn::parse2(tokens) {
            Ok(e) => e,
            Err(e) => {
                self.error(
                    codes::UNSUPPORTED_EXPR,
                    span,
                    format!("internal iterator expansion error: {e}"),
                );
                return err_expr(span);
            }
        };
        if post.is_empty() {
            return self.with_bindings(bindings, &parsed, expected, span);
        }
        // A `return`, `?` or jump out of the chain's own loops runs the
        // same steps first.
        let cleanup: syn::Expr = syn::parse_quote_spanned!(sp=> { #post });
        self.exit_cleanups.push((cleanup, self.labels.len()));
        let value = self.with_bindings(bindings, &parsed, expected, span);
        self.exit_cleanups.pop();
        value
    }

    #[allow(clippy::type_complexity)]
    fn terminal_parts<'s>(
        &mut self,
        sink: &'s Sink<'s>,
        res: &proc_macro2::Ident,
        done: &syn::Lifetime,
        expected: Option<&Ty>,
        sp: PSpan,
        bindings: &mut Vec<(proc_macro2::Ident, Expr, bool)>,
        pre: &mut TokenStream,
    ) -> Result<
        (
            Option<TokenStream>,
            TokenStream,
            Box<dyn Fn(&TokenStream, &syn::Lifetime) -> Result<TokenStream, String> + 's>,
        ),
        String,
    > {
        let done = done.clone();
        let res = res.clone();
        match sink {
            Sink::For { pat, body, label } => {
                let pat = (*pat).clone();
                let body = (*body).clone();
                let label = label.clone();
                Ok((
                    None,
                    quote!(()),
                    Box::new(move |e, seg| {
                        let mut b = body.clone();
                        redirect_jumps(&mut b, label.as_deref(), &done, seg);
                        Ok(quote_spanned!(sp=> let #pat = #e; #b))
                    }),
                ))
            }
            Sink::Terminal(t) => {
                let arg = |i: usize| t.args.get(i).copied();
                let need = |n: usize| -> Result<(), String> {
                    if t.args.len() == n {
                        Ok(())
                    } else {
                        Err(format!("`{}` takes {n} argument(s)", t.name))
                    }
                };
                let f0 = arg(0).cloned();
                let f1 = arg(1).cloned();
                let call = move |f: &Option<syn::Expr>,
                                 inputs: &[TokenStream]|
                      -> Result<syn::Expr, String> {
                    let f = f
                        .as_ref()
                        .ok_or_else(|| "missing closure argument".to_string())?;
                    inline_call(f, inputs, sp).map_err(str::to_string)
                };
                let target = self.collect_target(t, expected);
                let done2 = done.clone();
                let res2 = res.clone();
                let r = &res2;
                let d = &done2;
                let (init, result, f): (
                    TokenStream,
                    TokenStream,
                    Box<dyn Fn(&TokenStream, &syn::Lifetime) -> Result<TokenStream, String> + 's>,
                ) = match t.name.as_str() {
                    "for_each" => {
                        need(1)?;
                        (
                            quote!(()),
                            quote!(()),
                            Box::new(move |e, _| {
                                let c = call(&f0, &[e.clone()])?;
                                Ok(quote_spanned!(sp=> #c;))
                            }),
                        )
                    }
                    "count" => {
                        need(0)?;
                        let r = r.clone();
                        (
                            quote!(0usize),
                            quote!(#r),
                            Box::new(move |_, _| Ok(quote_spanned!(sp=> #r += 1;))),
                        )
                    }
                    "sum" | "product" => {
                        need(0)?;
                        let ty = self.sum_type(t, expected)?;
                        let zero = if t.name == "sum" { 0 } else { 1 };
                        let init_e = match &ty {
                            Ty::Float(_) => mk_lit(Lit::Float(zero as f64), ty.clone()),
                            _ => mk_lit(Lit::Int(zero), ty.clone()),
                        };
                        let init_id = format_ident!("{}_init", res, span = sp);
                        bindings.push((init_id.clone(), init_e, false));
                        let op = if t.name == "sum" {
                            quote!(+)
                        } else {
                            quote!(*)
                        };
                        let r = r.clone();
                        (
                            quote!(#init_id),
                            quote!(#r),
                            Box::new(move |e, _| Ok(quote_spanned!(sp=> #r = #r #op #e;))),
                        )
                    }
                    "min" | "max" => {
                        need(0)?;
                        let cmp = if t.name == "min" {
                            quote!(<)
                        } else {
                            quote!(>=)
                        };
                        let r = r.clone();
                        (
                            quote!(None),
                            quote!(#r),
                            Box::new(move |e, _| {
                                Ok(quote_spanned!(sp=>
                                    #r = match #r { None => Some(#e), Some(__mir_m) => if #e #cmp __mir_m { Some(#e) } else { Some(__mir_m) } };
                                ))
                            }),
                        )
                    }
                    "min_by_key" | "max_by_key" => {
                        need(1)?;
                        let cmp = if t.name == "min_by_key" {
                            quote!(<)
                        } else {
                            quote!(>=)
                        };
                        let r = r.clone();
                        let k2 = format_ident!("{}_key", r, span = sp);
                        pre.extend(quote_spanned!(sp=> let mut #k2 = None;));
                        (
                            quote!(None),
                            quote!(#r),
                            Box::new(move |e, _| {
                                let k = call(&f0, &[quote!(&#e)])?;
                                Ok(quote_spanned!(sp=>
                                    let __mir_k = #k;
                                    let __mir_better = match #k2 { None => true, Some(__mir_bk) => __mir_k #cmp __mir_bk };
                                    if __mir_better { #r = Some(#e); #k2 = Some(__mir_k); }
                                ))
                            }),
                        )
                    }
                    "min_by" | "max_by" => {
                        need(1)?;
                        let max = t.name == "max_by";
                        let r = r.clone();
                        (
                            quote!(None),
                            quote!(#r),
                            Box::new(move |e, _| {
                                let c = if max {
                                    call(&f0, &[quote!(&__mir_m), quote!(&#e)])?
                                } else {
                                    call(&f0, &[quote!(&#e), quote!(&__mir_m)])?
                                };
                                let cond = if max {
                                    quote!((#c) != std::cmp::Ordering::Greater)
                                } else {
                                    quote!((#c) == std::cmp::Ordering::Less)
                                };
                                Ok(quote_spanned!(sp=>
                                    #r = match #r { None => Some(#e), Some(__mir_m) => if #cond { Some(#e) } else { Some(__mir_m) } };
                                ))
                            }),
                        )
                    }
                    "fold" => {
                        need(2)?;
                        let init = t.args[0];
                        let r = r.clone();
                        (
                            quote!(#init),
                            quote!(#r),
                            Box::new(move |e, _| {
                                let c = call(&f1, &[quote!(#r), e.clone()])?;
                                Ok(quote_spanned!(sp=> #r = #c;))
                            }),
                        )
                    }
                    "any" | "all" => {
                        need(1)?;
                        let any = t.name == "any";
                        let r = r.clone();
                        let d = d.clone();
                        (
                            if any { quote!(false) } else { quote!(true) },
                            quote!(#r),
                            Box::new(move |e, _| {
                                let c = call(&f0, &[e.clone()])?;
                                Ok(if any {
                                    quote_spanned!(sp=> if #c { #r = true; break #d; })
                                } else {
                                    quote_spanned!(sp=> if !(#c) { #r = false; break #d; })
                                })
                            }),
                        )
                    }
                    "find" => {
                        need(1)?;
                        let r = r.clone();
                        let d = d.clone();
                        (
                            quote!(None),
                            quote!(#r),
                            Box::new(move |e, _| {
                                let c = call(&f0, &[quote!(&#e)])?;
                                Ok(quote_spanned!(sp=> if #c { #r = Some(#e); break #d; }))
                            }),
                        )
                    }
                    "find_map" => {
                        need(1)?;
                        let r = r.clone();
                        let d = d.clone();
                        (
                            quote!(None),
                            quote!(#r),
                            Box::new(move |e, _| {
                                let c = call(&f0, &[e.clone()])?;
                                Ok(
                                    quote_spanned!(sp=> match #c { Some(__mir_v) => { #r = Some(__mir_v); break #d; } None => {} }),
                                )
                            }),
                        )
                    }
                    "position" => {
                        need(1)?;
                        let r = r.clone();
                        let d = d.clone();
                        let p2 = format_ident!("{}_pos", r, span = sp);
                        pre.extend(quote_spanned!(sp=> let mut #p2 = 0usize;));
                        (
                            quote!(None),
                            quote!(#r),
                            Box::new(move |e, _| {
                                let c = call(&f0, &[e.clone()])?;
                                Ok(
                                    quote_spanned!(sp=> if #c { #r = Some(#p2); break #d; } #p2 += 1;),
                                )
                            }),
                        )
                    }
                    "last" => {
                        need(0)?;
                        let r = r.clone();
                        (
                            quote!(None),
                            quote!(#r),
                            Box::new(move |e, _| Ok(quote_spanned!(sp=> #r = Some(#e);))),
                        )
                    }
                    "nth" => {
                        need(1)?;
                        let n = t.args[0];
                        let r = r.clone();
                        let d = d.clone();
                        let c2 = format_ident!("{}_cnt", r, span = sp);
                        pre.extend(quote_spanned!(sp=> let mut #c2: usize = 0;));
                        (
                            quote!(None),
                            quote!(#r),
                            Box::new(move |e, _| {
                                Ok(
                                    quote_spanned!(sp=> if #c2 == #n { #r = Some(#e); break #d; } #c2 += 1;),
                                )
                            }),
                        )
                    }
                    "collect" => {
                        need(0)?;
                        let r = r.clone();
                        match target {
                            Some(CollectTarget::Vec) => (
                                quote!(Vec::new()),
                                quote!(#r),
                                Box::new(move |e, _| Ok(quote_spanned!(sp=> #r.push(#e);))),
                            ),
                            Some(CollectTarget::String) => (
                                quote!(String::new()),
                                quote!(#r),
                                Box::new(move |e, _| Ok(quote_spanned!(sp=> #r.push(#e);))),
                            ),
                            Some(CollectTarget::Open) => return Err(COLLECT_ANNOTATION.into()),
                            None => {
                                return Err(
                                    "`collect` builds a `Vec` or a `String` in dynamic modules"
                                        .into(),
                                );
                            }
                        }
                    }
                    other => return Err(format!("`{other}` is not supported on iterators")),
                };
                Ok((Some(init), result, f))
            }
        }
    }

    fn sum_type(&mut self, t: &Call<'_>, expected: Option<&Ty>) -> Result<Ty, String> {
        if let Some(tf) = t.turbofish
            && let Some(syn::GenericArgument::Type(ty)) = tf.args.first()
        {
            return Ok(self.lower_ty(ty));
        }
        match expected.map(|e| self.shallow(e)) {
            Some(t @ (Ty::Int(_) | Ty::Float(_))) => Ok(t),
            _ => Err(format!(
                "type annotations needed: write `.{}::<T>()` or annotate the result",
                t.name
            )),
        }
    }

    fn collect_target(&mut self, t: &Call<'_>, expected: Option<&Ty>) -> Option<CollectTarget> {
        let ty = if let Some(tf) = t.turbofish
            && let Some(syn::GenericArgument::Type(ty)) = tf.args.first()
        {
            Some(self.lower_ty(ty))
        } else {
            expected.map(|e| self.shallow(e))
        };
        let Some(ty) = ty else {
            return Some(CollectTarget::Open);
        };
        if let Some(e) = expected {
            self.vars.unify(&ty, e);
        }
        match self.shallow(&ty) {
            Ty::Vec(_) => Some(CollectTarget::Vec),
            Ty::String => Some(CollectTarget::String),
            Ty::Infer(_) => Some(CollectTarget::Open),
            _ => None,
        }
    }

    /// Per-stage state declarations; returns one state ident per stage.
    fn stage_state(
        &mut self,
        stages: &[Call<'_>],
        id: u32,
        base: usize,
        sp: PSpan,
        exit: &syn::Lifetime,
        pre: &mut TokenStream,
        bindings: &mut Vec<(proc_macro2::Ident, Expr, bool)>,
    ) -> Result<Vec<StageState>, String> {
        let mut out = Vec::new();
        for (k, s) in stages.iter().enumerate() {
            let st = format_ident!("__mir_st{}_{}", id, base + k, span = sp);
            match s.name.as_str() {
                "enumerate" | "skip" | "take" | "step_by" => {
                    pre.extend(quote_spanned!(sp=> let mut #st = 0usize;))
                }
                "skip_while" => pre.extend(quote_spanned!(sp=> let mut #st = true;)),
                "zip" => {}
                _ => {}
            }
            if matches!(s.name.as_str(), "take" | "skip" | "step_by") {
                let n = s
                    .args
                    .first()
                    .ok_or_else(|| format!("`{}` takes 1 argument", s.name))?;
                let lim = format_ident!("{}_n", st, span = sp);
                pre.extend(quote_spanned!(sp=> let #lim: usize = #n;));
            }
            let mut zip = None;
            if s.name == "zip" {
                let other = s.args.first().ok_or("`zip` takes 1 argument")?;
                let mut plan = match self.plan(other, true, Span::default()) {
                    Some(Ok(p)) if p.segments.len() == 1 => p,
                    _ => {
                        return Err("the argument of `.zip()` must be one range, array, slice, `Vec` or string iterator (with adapters, without `chain`)".into());
                    }
                };
                for (n, v) in std::mem::take(&mut plan.bound) {
                    let (s, _) = self.temp_stmt(&n, v, true);
                    self.iv_stmts.push(s);
                }
                let seg = &plan.segments[0];
                let stages: Vec<&Call<'_>> = seg.stages.iter().chain(plan.stages.iter()).collect();
                if stages.iter().any(|c| c.name == "zip") {
                    return Err(
                        "nested `.zip()` inside a `.zip()` argument is not supported".into(),
                    );
                }
                // The other iterator advances only when an element reaches
                // this stage; its exhaustion ends the zipped sequence. Its
                // adapters run in a loop of their own so `filter` skips
                // only its elements.
                let label = syn::Lifetime::new(&format!("'__mir_zip{id}_{}", base + k), sp);
                let (head, elem) =
                    self.source_tokens(&seg.source, id, 5000 + base + k, sp, exit, pre, bindings)?;
                let owned: Vec<Call<'_>> = stages
                    .iter()
                    .map(|c| Call {
                        name: c.name.clone(),
                        args: c.args.clone(),
                        turbofish: c.turbofish,
                        span: c.span,
                    })
                    .collect();
                let states =
                    self.stage_state(&owned, id, 7000 + (base + k) * 10, sp, exit, pre, bindings)?;
                let mut checks = TokenStream::new();
                let mut body = TokenStream::new();
                let mut cur: TokenStream = elem;
                for (j, (stage, state)) in owned.iter().zip(states.iter()).enumerate() {
                    let next = format_ident!("__mir_z{}_{}_{}", id, base + k, j, span = sp);
                    body.extend(self.stage_tokens(
                        stage,
                        &state.0,
                        state.1.as_ref(),
                        &cur,
                        &next,
                        &label,
                        exit,
                        sp,
                        &mut checks,
                    )?);
                    cur = quote!(#next);
                }
                let value = format_ident!("__mir_zv{}_{}", id, base + k, span = sp);
                zip = Some((
                    quote_spanned!(sp=> let #value = #label: loop { #checks #head #body break #label #cur; };),
                    quote!(#value),
                ));
            }
            out.push((st, zip));
            continue;
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn stage_tokens(
        &mut self,
        s: &Call<'_>,
        st: &proc_macro2::Ident,
        zip: Option<&(TokenStream, TokenStream)>,
        cur: &TokenStream,
        next: &proc_macro2::Ident,
        seg: &syn::Lifetime,
        exit: &syn::Lifetime,
        sp: PSpan,
        checks: &mut TokenStream,
    ) -> Result<TokenStream, String> {
        let f = s.args.first().copied();
        let call = |inputs: &[TokenStream]| -> Result<syn::Expr, String> {
            let f = f.ok_or_else(|| format!("`{}` takes a closure", s.name))?;
            inline_call(f, inputs, sp).map_err(str::to_string)
        };
        let lim = format_ident!("{}_n", st, span = sp);
        Ok(match s.name.as_str() {
            "map" => {
                let c = call(&[cur.clone()])?;
                quote_spanned!(sp=> let #next = #c;)
            }
            "filter" => {
                let c = call(&[quote!(&#cur)])?;
                quote_spanned!(sp=> if !(#c) { continue #seg; } let #next = #cur;)
            }
            "filter_map" => {
                let c = call(&[cur.clone()])?;
                quote_spanned!(sp=> let #next = match #c { Some(__mir_v) => __mir_v, None => continue #seg };)
            }
            // Over `Option` items only: a nested iterator needs a loop of
            // its own, so other items are rejected as mismatched types.
            "flat_map" => {
                let c = call(&[cur.clone()])?;
                quote_spanned!(sp=> let Some(#next) = (#c) else { continue #seg; };)
            }
            "flatten" => quote_spanned!(sp=> let Some(#next) = (#cur) else { continue #seg; };),
            "map_while" => {
                let c = call(&[cur.clone()])?;
                quote_spanned!(sp=> let #next = match #c { Some(__mir_v) => __mir_v, None => break #exit };)
            }
            "take_while" => {
                let c = call(&[quote!(&#cur)])?;
                quote_spanned!(sp=> if !(#c) { break #exit; } let #next = #cur;)
            }
            "skip_while" => {
                let c = call(&[quote!(&#cur)])?;
                quote_spanned!(sp=> if #st { if #c { continue #seg; } #st = false; } let #next = #cur;)
            }
            "inspect" => {
                let c = call(&[quote!(&#cur)])?;
                quote_spanned!(sp=> #c; let #next = #cur;)
            }
            "enumerate" => quote_spanned!(sp=> let #next = (#st, #cur); #st += 1;),
            "zip" => {
                let (head, elem) = zip.ok_or("`zip` takes 1 argument")?;
                quote_spanned!(sp=> #head let #next = (#cur, #elem);)
            }
            "copied" | "cloned" => quote_spanned!(sp=> let #next = *#cur;),
            "take" => {
                checks.extend(quote_spanned!(sp=> if #st >= #lim { break #exit; }));
                quote_spanned!(sp=> #st += 1; let #next = #cur;)
            }
            "skip" => {
                quote_spanned!(sp=> if #st < #lim { #st += 1; continue #seg; } let #next = #cur;)
            }
            "step_by" => {
                quote_spanned!(sp=> let __mir_keep = #st % #lim == 0; #st += 1; if !__mir_keep { continue #seg; } let #next = #cur;)
            }
            other => return Err(format!("`.{other}()` is not supported on iterators")),
        })
    }

    /// Head of a segment loop and the element expression.
    #[allow(clippy::too_many_arguments)]
    fn source_tokens(
        &mut self,
        src: &Source<'_>,
        id: u32,
        si: usize,
        sp: PSpan,
        seg: &syn::Lifetime,
        pre: &mut TokenStream,
        bindings: &mut Vec<(proc_macro2::Ident, Expr, bool)>,
    ) -> Result<(TokenStream, TokenStream), String> {
        let i = format_ident!("__mir_i{}_{}", id, si, span = sp);
        let e0 = format_ident!("__mir_x{}_{}", id, si, span = sp);
        match &src.kind {
            SourceKind::Range {
                start,
                end,
                inclusive,
            } => {
                let lo = format_ident!("__mir_lo{}_{}", id, si, span = sp);
                let hi = format_ident!("__mir_hi{}_{}", id, si, span = sp);
                let ex = format_ident!("__mir_ex{}_{}", id, si, span = sp);
                let Some(end) = end else {
                    if src.rev {
                        return Err("an unbounded range `a..` cannot be reversed".into());
                    }
                    // `a..`: unbounded; a later adapter or terminal ends it.
                    pre.extend(quote_spanned!(sp=> let mut #i = #start;));
                    let head = quote_spanned!(sp=> let #e0 = #i; #i += 1;);
                    return Ok((head, quote!(#e0)));
                };
                pre.extend(quote_spanned!(sp=> let #lo = #start; let #hi = #end;));
                let head = match (inclusive, src.rev) {
                    (false, false) => {
                        pre.extend(quote_spanned!(sp=> let mut #i = #lo;));
                        quote_spanned!(sp=> if #i >= #hi { break #seg; } let #e0 = #i; #i += 1;)
                    }
                    (true, false) => {
                        pre.extend(quote_spanned!(sp=> let mut #i = #lo; let mut #ex = #lo > #hi;));
                        quote_spanned!(sp=> if #ex { break #seg; } let #e0 = #i; if #i == #hi { #ex = true; } else { #i += 1; })
                    }
                    (false, true) => {
                        pre.extend(quote_spanned!(sp=> let mut #i = #hi;));
                        quote_spanned!(sp=> if #i <= #lo { break #seg; } #i -= 1; let #e0 = #i;)
                    }
                    (true, true) => {
                        pre.extend(quote_spanned!(sp=> let mut #i = #hi; let mut #ex = #lo > #hi;));
                        quote_spanned!(sp=> if #ex { break #seg; } let #e0 = #i; if #i == #lo { #ex = true; } else { #i -= 1; })
                    }
                };
                Ok((head, quote!(#e0)))
            }
            SourceKind::Drain(_) | SourceKind::DrainParts => {
                let base = src.base.expect("drain base");
                let seq = format_ident!("__mir_dv{}_{}", id, si, span = sp);
                let lo = format_ident!("__mir_lo{}_{}", id, si, span = sp);
                let hi = format_ident!("__mir_hi{}_{}", id, si, span = sp);
                if let SourceKind::Drain(args) = &src.kind {
                    let [syn::Expr::Range(range)] = &args[..] else {
                        return Err(
                            "`drain` takes a range written in place, such as `a..b` or `..`".into(),
                        );
                    };
                    let v = self.expr(base, None);
                    let r = match self.shallow(&v.ty) {
                        Ty::Ref(true, _) => v,
                        Ty::Ref(false, _) => return Err("`drain` needs a mutable `Vec`".into()),
                        Ty::Error => return Err(String::new()),
                        _ => self.autoref(v, true),
                    };
                    bindings.push((seq.clone(), r, false));
                    let start = match &range.start {
                        Some(e) => quote!(#e),
                        None => quote!(0),
                    };
                    let end = match (&range.end, &range.limits) {
                        (Some(e), syn::RangeLimits::Closed(_)) => quote!((#e) + 1),
                        (Some(e), _) => quote!(#e),
                        (None, _) => quote_spanned!(sp=> (*#seq).len()),
                    };
                    pre.extend(quote_spanned!(sp=>
                        let #lo: usize = #start;
                        let #hi: usize = #end;
                        if #lo > #hi || #hi > (*#seq).len() {
                            panic!("range end index {} out of range for slice of length {}", #hi, (*#seq).len());
                        }
                    ));
                } else {
                    let parts = format_ident!("__mir_dp{}_{}", id, si, span = sp);
                    let v = self.expr(base, None);
                    bindings.push((parts.clone(), v, false));
                    pre.extend(quote_spanned!(sp=>
                        let #seq = #parts.0;
                        let #lo: usize = #parts.1;
                        let #hi: usize = #parts.2;
                    ));
                }
                // Each element moves out where it lies; the range goes when
                // the chain ends.
                self.iter_post
                    .extend(quote_spanned!(sp=> (*#seq).__drain_settle(#lo, #hi);));
                let head = if src.rev {
                    pre.extend(quote_spanned!(sp=> let mut #i: usize = #hi;));
                    quote_spanned!(sp=> if #i <= #lo { break #seg; } #i -= 1; let #e0 = (*#seq).__take_at(#i);)
                } else {
                    pre.extend(quote_spanned!(sp=> let mut #i: usize = #lo;));
                    quote_spanned!(sp=> if #i >= #hi { break #seg; } let #e0 = (*#seq).__take_at(#i); #i += 1;)
                };
                Ok((head, quote!(#e0)))
            }
            SourceKind::SeqRef { .. }
            | SourceKind::SeqVal
            | SourceKind::Entries
            | SourceKind::Values => {
                let base = src.base.expect("seq base");
                // `a[lo..hi].iter()`: the source borrows the sub-slice.
                let v = match (base, &src.kind) {
                    (syn::Expr::Index(ix), SourceKind::SeqRef { mutable })
                        if matches!(ix.index.as_ref(), syn::Expr::Range(_)) =>
                    {
                        let syn::Expr::Range(range) = ix.index.as_ref() else {
                            unreachable!()
                        };
                        let span = self.span(ix);
                        self.sub_slice(&ix.expr, range, *mutable, span)
                    }
                    _ => self.expr(base, None),
                };
                let vt = self.shallow(&v.ty);
                let seq = format_ident!("__mir_seq{}_{}", id, si, span = sp);
                // Live `ModelList<M>` / `ModelListHandle<M>` iteration (`iter()`, `iter_mut()`, `entries()`).
                let list_info = match &vt {
                    Ty::ModelList(item, handle) => Some(((**item).clone(), *handle, false)),
                    Ty::Ref(m, inner) => match self.shallow(inner) {
                        Ty::ModelList(item, handle) => Some(((*item).clone(), handle, !m)),
                        _ => None,
                    },
                    _ => None,
                };
                if let Some((item_ty, handle, immutable_ref)) = list_info {
                    let is_live_field = !handle
                        && matches!(&v.kind, ExprKind::Field(base, _) if self.cx.is_model_ty(&self.shallow(&base.ty)));
                    if !handle && !is_live_field {
                        return Err(
                            "cannot iterate a staged `ModelList` before it is installed on a model"
                                .into(),
                        );
                    }
                    let mutable = matches!(src.kind, SourceKind::SeqRef { mutable: true });
                    let entries = matches!(src.kind, SourceKind::Entries);
                    if mutable {
                        if immutable_ref {
                            return Err("`iter_mut()` needs a mutable reference".into());
                        }
                        if !handle
                            && let ExprKind::Field(base, _) = &v.kind
                            && let Some(reason) = match &base.kind {
                                ExprKind::Deref(inner)
                                    if matches!(
                                        self.vars.shallow(&inner.ty),
                                        Ty::Ref(false, _)
                                    ) =>
                                {
                                    Some(
                                        "cannot mutate an owned model field through `&self`".into(),
                                    )
                                }
                                _ => self.immutable_reason(base),
                            }
                        {
                            return Err(format!(
                                "cannot call mutating method `iter_mut` on owned model list: {reason}"
                            ));
                        }
                    }
                    let mut list_val = if let Ty::Ref(_, inner) = self.shallow(&v.ty) {
                        super::expr::mk(ExprKind::Deref(Box::new(v)), *inner, self.span(base))
                    } else {
                        v
                    };
                    list_val.ty = Ty::ModelList(Box::new(item_ty), true);
                    bindings.push((seq.clone(), list_val, false));
                    let item_var = format_ident!("__mir_item{}_{}", id, si, span = sp);
                    let id_var = format_ident!("__mir_id{}_{}", id, si, span = sp);
                    let fetch = if entries {
                        quote_spanned!(sp=>
                            let Some(#item_var) = #seq.get(#i) else { break #seg; };
                            let Some(#id_var) = #seq.id_of(#item_var) else { break #seg; };
                            let #e0 = (#id_var, #item_var);
                        )
                    } else if mutable {
                        quote_spanned!(sp=>
                            let Some(#e0) = #seq.get_mut(#i) else { break #seg; };
                        )
                    } else {
                        quote_spanned!(sp=>
                            let Some(#e0) = #seq.get(#i) else { break #seg; };
                        )
                    };
                    let head = if src.rev {
                        pre.extend(quote_spanned!(sp=> let mut #i: usize = #seq.len();));
                        quote_spanned!(sp=> if #i == 0 { break #seg; } #i -= 1; #fetch)
                    } else {
                        pre.extend(quote_spanned!(sp=> let mut #i: usize = 0;));
                        quote_spanned!(sp=> if #i >= #seq.len() { break #seg; } #fetch #i += 1;)
                    };
                    return Ok((head, quote!(#e0)));
                }
                // Live `ModelMap<K, M>` / `ModelMapHandle<K, M>` iteration
                // (`iter()`, `iter_mut()`, `entries()`, `values()`).
                let map_info = match &vt {
                    Ty::ModelMap(k, item, handle) => {
                        Some(((**k).clone(), (**item).clone(), *handle, false))
                    }
                    Ty::Ref(m, inner) => match self.shallow(inner) {
                        Ty::ModelMap(k, item, handle) => {
                            Some(((*k).clone(), (*item).clone(), handle, !m))
                        }
                        _ => None,
                    },
                    _ => None,
                };
                if let Some((key_ty, item_ty, handle, immutable_ref)) = map_info {
                    let is_live_field = !handle
                        && matches!(&v.kind, ExprKind::Field(base, _) if self.cx.is_model_ty(&self.shallow(&base.ty)));
                    if !handle && !is_live_field {
                        return Err(
                            "cannot iterate a staged `ModelMap` before it is installed on a model"
                                .into(),
                        );
                    }
                    let mutable = matches!(src.kind, SourceKind::SeqRef { mutable: true });
                    let entries = matches!(src.kind, SourceKind::Entries);
                    let values = matches!(src.kind, SourceKind::Values);
                    if mutable {
                        if immutable_ref {
                            return Err("`iter_mut()` needs a mutable reference".into());
                        }
                        if !handle
                            && let ExprKind::Field(base, _) = &v.kind
                            && let Some(reason) = match &base.kind {
                                ExprKind::Deref(inner)
                                    if matches!(
                                        self.vars.shallow(&inner.ty),
                                        Ty::Ref(false, _)
                                    ) =>
                                {
                                    Some(
                                        "cannot mutate an owned model field through `&self`".into(),
                                    )
                                }
                                _ => self.immutable_reason(base),
                            }
                        {
                            return Err(format!(
                                "cannot call mutating method `iter_mut` on owned model map: {reason}"
                            ));
                        }
                    }
                    let mut map_val = if let Ty::Ref(_, inner) = self.shallow(&v.ty) {
                        super::expr::mk(ExprKind::Deref(Box::new(v)), *inner, self.span(base))
                    } else {
                        v
                    };
                    map_val.ty = Ty::ModelMap(Box::new(key_ty), Box::new(item_ty), true);
                    bindings.push((seq.clone(), map_val, false));
                    let key_var = format_ident!("__mir_key{}_{}", id, si, span = sp);
                    let item_var = format_ident!("__mir_item{}_{}", id, si, span = sp);
                    let id_var = format_ident!("__mir_id{}_{}", id, si, span = sp);
                    let fetch = if entries {
                        quote_spanned!(sp=>
                            let Some(#item_var) = #seq.value_at(#i) else { break #seg; };
                            let Some(#id_var) = #seq.id_of(#item_var) else { break #seg; };
                            let #e0 = (#id_var, #item_var);
                        )
                    } else if values {
                        quote_spanned!(sp=>
                            let Some(#e0) = #seq.value_at(#i) else { break #seg; };
                        )
                    } else if mutable {
                        quote_spanned!(sp=>
                            let Some(#key_var) = #seq.key_at(#i) else { break #seg; };
                            let Some(#item_var) = #seq.value_at_mut(#i) else { break #seg; };
                            let #e0 = (&#key_var, #item_var);
                        )
                    } else {
                        quote_spanned!(sp=>
                            let Some(#key_var) = #seq.key_at(#i) else { break #seg; };
                            let Some(#item_var) = #seq.value_at(#i) else { break #seg; };
                            let #e0 = (&#key_var, #item_var);
                        )
                    };
                    let head = if src.rev {
                        pre.extend(quote_spanned!(sp=> let mut #i: usize = #seq.len();));
                        quote_spanned!(sp=> if #i == 0 { break #seg; } #i -= 1; #fetch)
                    } else {
                        pre.extend(quote_spanned!(sp=> let mut #i: usize = 0;));
                        quote_spanned!(sp=> if #i >= #seq.len() { break #seg; } #fetch #i += 1;)
                    };
                    return Ok((head, quote!(#e0)));
                }
                // Live `ModelSet<K>` / `ModelSetHandle<K>` iteration (`iter()`, `values()`).
                let set_info = match &vt {
                    Ty::ModelSet(k, handle) => Some(((**k).clone(), *handle)),
                    Ty::Ref(_, inner) => match self.shallow(inner) {
                        Ty::ModelSet(k, handle) => Some(((*k).clone(), handle)),
                        _ => None,
                    },
                    _ => None,
                };
                if let Some((key_ty, handle)) = set_info {
                    let is_live_field = !handle
                        && matches!(&v.kind, ExprKind::Field(base, _) if self.cx.is_model_ty(&self.shallow(&base.ty)));
                    if !handle && !is_live_field {
                        return Err(
                            "cannot iterate a staged `ModelSet` before it is installed on a model"
                                .into(),
                        );
                    }
                    if matches!(src.kind, SourceKind::SeqRef { mutable: true }) {
                        return Err("`iter_mut()` is not supported on `ModelSet`".into());
                    }
                    let by_ref = matches!(src.kind, SourceKind::SeqRef { mutable: false });
                    let mut set_val = if let Ty::Ref(_, inner) = self.shallow(&v.ty) {
                        super::expr::mk(ExprKind::Deref(Box::new(v)), *inner, self.span(base))
                    } else {
                        v
                    };
                    set_val.ty = Ty::ModelSet(Box::new(key_ty), true);
                    bindings.push((seq.clone(), set_val, false));
                    let key_var = format_ident!("__mir_key{}_{}", id, si, span = sp);
                    let fetch = if by_ref {
                        quote_spanned!(sp=>
                            let Some(#key_var) = #seq.key_at(#i) else { break #seg; };
                            let #e0 = &#key_var;
                        )
                    } else {
                        quote_spanned!(sp=>
                            let Some(#e0) = #seq.key_at(#i) else { break #seg; };
                        )
                    };
                    let head = if src.rev {
                        pre.extend(quote_spanned!(sp=> let mut #i: usize = #seq.len();));
                        quote_spanned!(sp=> if #i == 0 { break #seg; } #i -= 1; #fetch)
                    } else {
                        pre.extend(quote_spanned!(sp=> let mut #i: usize = 0;));
                        quote_spanned!(sp=> if #i >= #seq.len() { break #seg; } #fetch #i += 1;)
                    };
                    return Ok((head, quote!(#e0)));
                }
                if matches!(src.kind, SourceKind::Entries) {
                    let shown = self.show(&vt);
                    return Err(format!("`entries()` is not supported on `{shown}`"));
                }
                if matches!(src.kind, SourceKind::Values) {
                    let shown = self.show(&vt);
                    return Err(format!("`values()` is not supported on `{shown}`"));
                }
                // A range value iterates like the literal range it holds.
                if let (SourceKind::SeqVal, Ty::Range(_, inclusive)) = (&src.kind, &vt) {
                    let inclusive = *inclusive;
                    bindings.push((seq.clone(), v, false));
                    let start: syn::Expr = syn::parse_quote_spanned!(sp=> #seq.__lo);
                    let end: syn::Expr = syn::parse_quote_spanned!(sp=> #seq.__hi);
                    let range = Source {
                        kind: SourceKind::Range {
                            start,
                            end: Some(end),
                            inclusive,
                        },
                        base: None,
                        rev: src.rev,
                    };
                    return self.source_tokens(&range, id, si, sp, seg, pre, bindings);
                }
                // `Option<T>` iterates 0 or 1 times (by value via `.take()`,
                // or by reference via `.as_ref()` / `.as_mut()`).
                let is_opt_ref = match (&src.kind, &vt) {
                    (SourceKind::SeqRef { mutable }, Ty::Ref(m, inner))
                        if matches!(self.shallow(inner), Ty::Option(_)) =>
                    {
                        if *mutable && !m {
                            return Err("`iter_mut()` needs a mutable reference".into());
                        }
                        Some((*mutable, false))
                    }
                    (SourceKind::SeqRef { mutable }, Ty::Option(_)) => Some((*mutable, true)),
                    (SourceKind::SeqVal, Ty::Ref(m, inner))
                        if matches!(self.shallow(inner), Ty::Option(_)) =>
                    {
                        Some((*m, false))
                    }
                    _ => None,
                };
                if let (SourceKind::SeqVal, Ty::Option(_)) = (&src.kind, &vt) {
                    bindings.push((seq.clone(), v, true));
                    let head =
                        quote_spanned!(sp=> let Some(#e0) = #seq.take() else { break #seg; };);
                    return Ok((head, quote!(#e0)));
                }
                if let Some((mutable, needs_autoref)) = is_opt_ref {
                    let bound = if needs_autoref {
                        self.autoref(v, mutable)
                    } else {
                        v
                    };
                    bindings.push((seq.clone(), bound, false));
                    pre.extend(quote_spanned!(sp=> let mut #i: usize = 0;));
                    let head = if mutable {
                        quote_spanned!(sp=> if #i > 0 { break #seg; } #i = 1; let Some(#e0) = (*#seq).as_mut() else { break #seg; };)
                    } else {
                        quote_spanned!(sp=> if #i > 0 { break #seg; } #i = 1; let Some(#e0) = (*#seq).as_ref() else { break #seg; };)
                    };
                    return Ok((head, quote!(#e0)));
                }
                let (by_ref, mutable) = match (&src.kind, &vt) {
                    (SourceKind::SeqRef { mutable: false }, Ty::Cow(elem)) => {
                        let span = v.span;
                        let r = self.autoref(v, false);
                        let s = self.cow_as_slice(r, (**elem).clone(), span);
                        bindings.push((seq.clone(), s, false));
                        (true, false)
                    }
                    (SourceKind::SeqRef { mutable: false }, Ty::Ref(_, inner))
                        if matches!(self.shallow(inner), Ty::Cow(_)) =>
                    {
                        let Ty::Cow(elem) = self.shallow(inner) else {
                            unreachable!()
                        };
                        let span = v.span;
                        let s = self.cow_as_slice(v, (*elem).clone(), span);
                        bindings.push((seq.clone(), s, false));
                        (true, false)
                    }
                    (SourceKind::SeqVal, Ty::Ref(false, inner))
                        if matches!(self.shallow(inner), Ty::Cow(_)) =>
                    {
                        let Ty::Cow(elem) = self.shallow(inner) else {
                            unreachable!()
                        };
                        let span = v.span;
                        let s = self.cow_as_slice(v, (*elem).clone(), span);
                        bindings.push((seq.clone(), s, false));
                        (true, false)
                    }
                    (SourceKind::SeqRef { mutable }, Ty::Ref(m, _)) => {
                        if *mutable && !m {
                            return Err("`iter_mut()` needs a mutable reference".into());
                        }
                        bindings.push((seq.clone(), v, false));
                        (true, *mutable)
                    }
                    (SourceKind::SeqRef { mutable }, _) => {
                        let r = self.autoref(v, *mutable);
                        bindings.push((seq.clone(), r, false));
                        (true, *mutable)
                    }
                    (SourceKind::SeqVal, Ty::Ref(m, _)) => {
                        let m = *m;
                        bindings.push((seq.clone(), v, false));
                        (true, m)
                    }
                    (SourceKind::SeqVal, Ty::Array(..) | Ty::Vec(_)) => {
                        bindings.push((seq.clone(), v, false));
                        (false, false)
                    }
                    (_, Ty::Error) => return Err(String::new()),
                    (_, other) => {
                        let shown = self.show(other);
                        return Err(format!("`{shown}` is not iterable here"));
                    }
                };
                let elem = match (by_ref, mutable) {
                    (true, true) => quote_spanned!(sp=> &mut (*#seq)[#i]),
                    (true, false) => quote_spanned!(sp=> &(*#seq)[#i]),
                    (false, _) => quote_spanned!(sp=> #seq[#i]),
                };
                let len = if by_ref {
                    quote_spanned!(sp=> (*#seq).len())
                } else {
                    quote_spanned!(sp=> #seq.len())
                };
                let head = if src.rev {
                    pre.extend(quote_spanned!(sp=> let mut #i: usize = #len;));
                    quote_spanned!(sp=> if #i == 0 { break #seg; } #i -= 1; let #e0 = #elem;)
                } else {
                    pre.extend(quote_spanned!(sp=> let mut #i: usize = 0;));
                    quote_spanned!(sp=> if #i >= #len { break #seg; } let #e0 = #elem; #i += 1;)
                };
                Ok((head, quote!(#e0)))
            }
            SourceKind::Windows(size) => {
                let base = src.base.expect("slice base");
                let v = self.expr(base, None);
                let vt = self.shallow(&v.ty);
                let inner = match &vt {
                    Ty::Ref(_, inner) => self.shallow(inner),
                    other => other.clone(),
                };
                if !matches!(
                    inner,
                    Ty::Array(..) | Ty::Slice(_) | Ty::Vec(_) | Ty::Cow(_)
                ) {
                    if !vt.contains_error() {
                        let shown = self.show(&vt);
                        return Err(format!("`{shown}` does not support `windows`"));
                    }
                    return Err(String::new());
                }
                let seq = format_ident!("__mir_win_seq{}_{}", id, si, span = sp);
                let w = format_ident!("__mir_win_sz{}_{}", id, si, span = sp);
                let i = format_ident!("__mir_win_i{}_{}", id, si, span = sp);
                let n = format_ident!("__mir_win_n{}_{}", id, si, span = sp);
                let e0 = format_ident!("__mir_win_e{}_{}", id, si, span = sp);
                let vspan = v.span;
                match &vt {
                    Ty::Cow(elem) => {
                        let s = self.cow_as_slice(v, (**elem).clone(), vspan);
                        bindings.push((seq.clone(), s, false));
                    }
                    Ty::Ref(_, inner) if matches!(self.shallow(inner), Ty::Cow(_)) => {
                        let Ty::Cow(elem) = self.shallow(inner) else {
                            unreachable!()
                        };
                        let s = self.cow_as_slice(v, (*elem).clone(), vspan);
                        bindings.push((seq.clone(), s, false));
                    }
                    Ty::Ref(_, _) => bindings.push((seq.clone(), v, false)),
                    _ => {
                        let r = self.autoref(v, false);
                        bindings.push((seq.clone(), r, false));
                    }
                }
                let size_v = self.expr_coerce(size, &Ty::usize());
                bindings.push((w.clone(), size_v, false));
                pre.extend(quote_spanned!(sp=>
                    if #w == 0 { panic!("window size must be non-zero"); }
                    let #n: usize = if (*#seq).len() < #w { 0 } else { (*#seq).len() - #w + 1 };
                ));
                let head = if src.rev {
                    pre.extend(quote_spanned!(sp=> let mut #i: usize = #n;));
                    quote_spanned!(sp=> if #i == 0 { break #seg; } #i -= 1; let #e0 = &(*#seq)[#i..(#i + #w)];)
                } else {
                    pre.extend(quote_spanned!(sp=> let mut #i: usize = 0;));
                    quote_spanned!(sp=> if #i >= #n { break #seg; } let #e0 = &(*#seq)[#i..(#i + #w)]; #i += 1;)
                };
                Ok((head, quote!(#e0)))
            }
            SourceKind::Chunks(size) => {
                let base = src.base.expect("slice base");
                let v = self.expr(base, None);
                let vt = self.shallow(&v.ty);
                let inner = match &vt {
                    Ty::Ref(_, inner) => self.shallow(inner),
                    other => other.clone(),
                };
                if !matches!(
                    inner,
                    Ty::Array(..) | Ty::Slice(_) | Ty::Vec(_) | Ty::Cow(_)
                ) {
                    if !vt.contains_error() {
                        let shown = self.show(&vt);
                        return Err(format!("`{shown}` does not support `chunks`"));
                    }
                    return Err(String::new());
                }
                let seq = format_ident!("__mir_chk_seq{}_{}", id, si, span = sp);
                let w = format_ident!("__mir_chk_sz{}_{}", id, si, span = sp);
                let i = format_ident!("__mir_chk_i{}_{}", id, si, span = sp);
                let end = format_ident!("__mir_chk_end{}_{}", id, si, span = sp);
                let e0 = format_ident!("__mir_chk_e{}_{}", id, si, span = sp);
                let vspan = v.span;
                match &vt {
                    Ty::Cow(elem) => {
                        let s = self.cow_as_slice(v, (**elem).clone(), vspan);
                        bindings.push((seq.clone(), s, false));
                    }
                    Ty::Ref(_, inner) if matches!(self.shallow(inner), Ty::Cow(_)) => {
                        let Ty::Cow(elem) = self.shallow(inner) else {
                            unreachable!()
                        };
                        let s = self.cow_as_slice(v, (*elem).clone(), vspan);
                        bindings.push((seq.clone(), s, false));
                    }
                    Ty::Ref(_, _) => bindings.push((seq.clone(), v, false)),
                    _ => {
                        let r = self.autoref(v, false);
                        bindings.push((seq.clone(), r, false));
                    }
                }
                let size_v = self.expr_coerce(size, &Ty::usize());
                bindings.push((w.clone(), size_v, false));
                pre.extend(quote_spanned!(sp=>
                    if #w == 0 { panic!("chunk size must be non-zero"); }
                ));
                let head = if src.rev {
                    let count = format_ident!("__mir_chk_n{}_{}", id, si, span = sp);
                    pre.extend(quote_spanned!(sp=>
                        let mut #count: usize = (*#seq).len().div_ceil(#w);
                    ));
                    quote_spanned!(sp=>
                        if #count == 0 { break #seg; }
                        #count -= 1;
                        let #i: usize = #count * #w;
                        let #end: usize = if #i + #w < (*#seq).len() { #i + #w } else { (*#seq).len() };
                        let #e0 = &(*#seq)[#i..#end];
                    )
                } else {
                    pre.extend(quote_spanned!(sp=> let mut #i: usize = 0;));
                    quote_spanned!(sp=>
                        if #i >= (*#seq).len() { break #seg; }
                        let #end: usize = if #i + #w < (*#seq).len() { #i + #w } else { (*#seq).len() };
                        let #e0 = &(*#seq)[#i..#end];
                        #i = #end;
                    )
                };
                Ok((head, quote!(#e0)))
            }
            SourceKind::Split(pat) => {
                if src.rev {
                    return Err("`split(..).rev()` is not supported; use `rsplit`".into());
                }
                let base = src.base.expect("str base");
                let v = self.expr(base, None);
                let v = self.as_str_ref(v);
                let s = format_ident!("__mir_str{}_{}", id, si, span = sp);
                bindings.push((s.clone(), v, false));
                let p = self.expr(pat, None);
                let ps = format_ident!("__mir_pat{}_{}", id, si, span = sp);
                let done = format_ident!("__mir_done{}_{}", id, si, span = sp);
                let pat_str = if let Ty::Char = self.shallow(&p.ty) {
                    let c = format_ident!("__mir_pc{}_{}", id, si, span = sp);
                    bindings.push((c.clone(), p, false));
                    pre.extend(quote_spanned!(sp=> let #ps = #c.to_string();));
                    quote_spanned!(sp=> #ps.as_str())
                } else {
                    bindings.push((ps.clone(), p, false));
                    quote_spanned!(sp=> #ps)
                };
                pre.extend(quote_spanned!(sp=>
                    if #pat_str.is_empty() {
                        __mir_trap!(2, "`split` with an empty pattern is not supported");
                    }
                    let mut #i: usize = 0;
                    let mut #done = false;
                ));
                let head = quote_spanned!(sp=>
                    if #done { break #seg; }
                    let __mir_rest = #s.__slice(#i, #s.len());
                    let #e0 = match __mir_rest.find(#pat_str) {
                        Some(k) => {
                            let __mir_part = #s.__slice(#i, #i + k);
                            #i = #i + k + #pat_str.len();
                            __mir_part
                        }
                        None => { #done = true; __mir_rest }
                    };
                );
                Ok((head, quote!(#e0)))
            }
            SourceKind::Chars | SourceKind::CharIndices | SourceKind::Bytes => {
                let base = src.base.expect("str base");
                let v = self.expr(base, None);
                let v = self.as_str_ref(v);
                let s = format_ident!("__mir_str{}_{}", id, si, span = sp);
                bindings.push((s.clone(), v, false));
                let head = match (&src.kind, src.rev) {
                    (SourceKind::Bytes, false) => {
                        pre.extend(quote_spanned!(sp=> let mut #i: usize = 0;));
                        quote_spanned!(sp=> if #i >= #s.len() { break #seg; } let #e0 = #s.__byte_at(#i); #i += 1;)
                    }
                    (SourceKind::Bytes, true) => {
                        pre.extend(quote_spanned!(sp=> let mut #i: usize = #s.len();));
                        quote_spanned!(sp=> if #i == 0 { break #seg; } #i -= 1; let #e0 = #s.__byte_at(#i);)
                    }
                    (SourceKind::Chars, false) => {
                        pre.extend(quote_spanned!(sp=> let mut #i: usize = 0;));
                        quote_spanned!(sp=> let #e0 = match #s.__next_char(&mut #i) { Some(c) => c, None => break #seg };)
                    }
                    (SourceKind::Chars, true) => {
                        pre.extend(quote_spanned!(sp=> let mut #i: usize = #s.len();));
                        quote_spanned!(sp=> let #e0 = match #s.__prev_char(&mut #i) { Some(c) => c, None => break #seg };)
                    }
                    (SourceKind::CharIndices, false) => {
                        pre.extend(quote_spanned!(sp=> let mut #i: usize = 0;));
                        quote_spanned!(sp=> let __mir_at = #i; let #e0 = match #s.__next_char(&mut #i) { Some(c) => (__mir_at, c), None => break #seg };)
                    }
                    (SourceKind::CharIndices, true) => {
                        pre.extend(quote_spanned!(sp=> let mut #i: usize = #s.len();));
                        quote_spanned!(sp=> let #e0 = match #s.__prev_char(&mut #i) { Some(c) => (#i, c), None => break #seg };)
                    }
                    _ => unreachable!(),
                };
                Ok((head, quote!(#e0)))
            }
        }
    }
}

/// State variable of a stage, and for `zip` the other iterator's head and element.
type StageState = (proc_macro2::Ident, Option<(TokenStream, TokenStream)>);

enum CollectTarget {
    Vec,
    String,
    /// Not known where `collect` is written.
    Open,
}

/// rustc's error for a `collect` whose collection type nothing gives.
const COLLECT_ANNOTATION: &str = "type annotations needed";

enum Sink<'e> {
    For {
        pat: &'e syn::Pat,
        body: &'e syn::Block,
        label: Option<String>,
    },
    Terminal(Call<'e>),
}

fn mk_lit(l: Lit, ty: Ty) -> Expr {
    Expr {
        kind: ExprKind::Lit(l),
        ty,
        span: Span::default(),
    }
}

/// Redirect `break` / `continue` in a `for` body: unlabeled `break` (and
/// `break 'label` of this loop) exits the whole expansion; `continue` goes to
/// the current segment loop. Nested loops and closures are left alone.
fn redirect_jumps(
    b: &mut syn::Block,
    label: Option<&str>,
    done: &syn::Lifetime,
    seg: &syn::Lifetime,
) {
    struct V<'a> {
        label: Option<&'a str>,
        done: &'a syn::Lifetime,
        seg: &'a syn::Lifetime,
        depth: u32,
    }
    impl syn::visit_mut::VisitMut for V<'_> {
        fn visit_expr_mut(&mut self, e: &mut syn::Expr) {
            match e {
                syn::Expr::Loop(_) | syn::Expr::While(_) | syn::Expr::ForLoop(_) => {
                    self.depth += 1;
                    syn::visit_mut::visit_expr_mut(self, e);
                    self.depth -= 1;
                    return;
                }
                syn::Expr::Closure(_) => return,
                syn::Expr::Break(br) => {
                    let ours = match &br.label {
                        None => self.depth == 0,
                        Some(l) => Some(l.ident.unraw().to_string().as_str()) == self.label,
                    };
                    if ours {
                        br.label = Some(self.done.clone());
                    }
                }
                syn::Expr::Continue(c) => {
                    let ours = match &c.label {
                        None => self.depth == 0,
                        Some(l) => Some(l.ident.unraw().to_string().as_str()) == self.label,
                    };
                    if ours {
                        c.label = Some(self.seg.clone());
                    }
                }
                _ => {}
            }
            syn::visit_mut::visit_expr_mut(self, e);
        }
    }
    let mut v = V {
        label,
        done,
        seg,
        depth: 0,
    };
    syn::visit_mut::VisitMut::visit_block_mut(&mut v, b);
}
