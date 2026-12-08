//! `macro_rules!` definitions and expansion.

use std::collections::BTreeMap;

use proc_macro2::{Delimiter, Group, Ident, Punct, TokenStream, TokenTree};
use quote::ToTokens;
use syn::ext::IdentExt;
use syn::parse::{ParseBuffer, ParseStream, Parser};

/// Default maximum macro expansion nesting depth.
pub const DEFAULT_MAX_DEPTH: u32 = 64;
/// Default maximum nested non-tail expression macro calls active on the
/// compiler's Rust stack at once (protects debug 2 MiB stacks from `1 + m!()`).
pub const DEFAULT_MAX_EXPR_STACK_DEPTH: u32 = 12;
/// Default maximum macro matching/expansion/repetition steps per crate.
pub const DEFAULT_MAX_STEPS: usize = 4096;
/// Default maximum emitted token trees across all macro expansions per crate.
pub const DEFAULT_MAX_EMITTED_TOKENS: usize = 65_536;

/// Shared resource budget threaded across matching, transcription, item-level
/// recursive expansion, and expression-level recursive expansion.
#[derive(Clone, Debug)]
pub struct MacroBudget {
    pub max_depth: u32,
    pub max_steps: usize,
    pub max_emitted_tokens: usize,
    pub steps: usize,
    pub emitted_tokens: usize,
}

impl Default for MacroBudget {
    fn default() -> Self {
        Self {
            max_depth: DEFAULT_MAX_DEPTH,
            max_steps: DEFAULT_MAX_STEPS,
            max_emitted_tokens: DEFAULT_MAX_EMITTED_TOKENS,
            steps: 0,
            emitted_tokens: 0,
        }
    }
}

impl MacroBudget {
    pub fn enter_depth(&self, depth: u32, name: &str) -> Result<(), String> {
        if depth >= self.max_depth {
            return Err(format!(
                "macro expansion recursion limit ({}) reached while expanding `{name}!`",
                self.max_depth
            ));
        }
        Ok(())
    }

    pub fn charge_step(&mut self, name: &str) -> Result<(), String> {
        self.steps = self.steps.saturating_add(1);
        if self.steps > self.max_steps {
            return Err(format!(
                "macro expansion step budget ({}) exceeded while expanding `{name}!`",
                self.max_steps
            ));
        }
        Ok(())
    }

    pub fn charge_tokens(&mut self, count: usize, name: &str) -> Result<(), String> {
        self.emitted_tokens = self.emitted_tokens.saturating_add(count);
        if self.emitted_tokens > self.max_emitted_tokens {
            return Err(format!(
                "macro expansion token budget ({}) exceeded while expanding `{name}!`",
                self.max_emitted_tokens
            ));
        }
        Ok(())
    }

    fn charge_token_stream(&mut self, stream: &TokenStream, name: &str) -> Result<(), String> {
        for tt in stream.clone() {
            self.charge_tokens(1, name)?;
            if let TokenTree::Group(g) = tt {
                self.charge_token_stream(&g.stream(), name)?;
            }
        }
        Ok(())
    }
}

/// A parsed `macro_rules!` definition.
#[derive(Clone, Debug)]
pub struct MacroDef {
    pub name: String,
    arms: Vec<MacroArm>,
}

#[derive(Clone, Debug)]
struct MacroArm {
    matcher: Vec<Matcher>,
    body: TokenStream,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FragSpec {
    Ident,
    Expr,
    Ty,
    Lit,
    Path,
    Pat,
    PatParam,
    Stmt,
    Block,
    Item,
    Meta,
    Vis,
    Lifetime,
    Tt,
}

impl FragSpec {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "ident" => Self::Ident,
            "expr" => Self::Expr,
            "ty" => Self::Ty,
            "literal" => Self::Lit,
            "path" => Self::Path,
            "pat" => Self::Pat,
            "pat_param" => Self::PatParam,
            "stmt" => Self::Stmt,
            "block" => Self::Block,
            "item" => Self::Item,
            "meta" => Self::Meta,
            "vis" => Self::Vis,
            "lifetime" => Self::Lifetime,
            "tt" => Self::Tt,
            _ => return None,
        })
    }

    fn parse_fragment(self, input: ParseStream<'_>) -> syn::Result<TokenStream> {
        match self {
            Self::Ident => Ok(Ident::parse_any(input)?.into_token_stream()),
            Self::Expr => {
                let expr = input.parse::<syn::Expr>()?;
                let tokens = expr.to_token_stream();
                // Preserve operator precedence for compound expressions without
                // wrapping simple literals/paths/idents that DSLs inspect directly.
                if matches!(
                    expr,
                    syn::Expr::Lit(_)
                        | syn::Expr::Path(_)
                        | syn::Expr::Paren(_)
                        | syn::Expr::Group(_)
                        | syn::Expr::Block(_)
                ) {
                    Ok(tokens)
                } else {
                    Ok(TokenTree::Group(Group::new(Delimiter::None, tokens)).into())
                }
            }
            Self::Ty => Ok(input.parse::<syn::Type>()?.into_token_stream()),
            Self::Lit => Ok(input.parse::<syn::Lit>()?.into_token_stream()),
            Self::Path => Ok(input.parse::<syn::Path>()?.into_token_stream()),
            Self::Pat => Ok(syn::Pat::parse_multi_with_leading_vert(input)?.into_token_stream()),
            Self::PatParam => Ok(syn::Pat::parse_single(input)?.into_token_stream()),
            Self::Stmt => Ok(input.parse::<syn::Stmt>()?.into_token_stream()),
            Self::Block => Ok(input.parse::<syn::Block>()?.into_token_stream()),
            Self::Item => Ok(input.parse::<syn::Item>()?.into_token_stream()),
            Self::Meta => Ok(input.parse::<syn::Meta>()?.into_token_stream()),
            Self::Vis => Ok(input.parse::<syn::Visibility>()?.into_token_stream()),
            Self::Lifetime => Ok(input.parse::<syn::Lifetime>()?.into_token_stream()),
            Self::Tt => Ok(input.parse::<TokenTree>()?.into_token_stream()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RepKind {
    ZeroOrMore,
    OneOrMore,
    ZeroOrOne,
}

#[derive(Clone, Debug)]
enum Matcher {
    Var {
        name: String,
        frag: FragSpec,
    },
    Repeat {
        inner: Vec<Matcher>,
        sep: Option<TokenTree>,
        kind: RepKind,
    },
    Group {
        delim: Delimiter,
        inner: Vec<Matcher>,
    },
    Literal(TokenTree),
}

#[derive(Clone, Debug)]
enum Binding {
    Single(TokenStream),
    Seq(Vec<Binding>),
}

type Bindings = BTreeMap<String, Binding>;

impl MacroDef {
    pub fn parse(name: String, body: &TokenStream) -> Result<Self, String> {
        let tokens: Vec<TokenTree> = body.clone().into_iter().collect();
        let mut i = 0;
        let mut arms = Vec::new();
        while i < tokens.len() {
            let TokenTree::Group(pat_group) = &tokens[i] else {
                return Err(format!(
                    "expected matcher group in `macro_rules! {name}`, found `{}`",
                    tokens[i]
                ));
            };
            i += 1;
            if !is_punct(&tokens, i, '=') || !is_punct(&tokens, i + 1, '>') {
                return Err(format!("expected `=>` in `macro_rules! {name}`"));
            }
            i += 2;
            let Some(TokenTree::Group(body_group)) = tokens.get(i) else {
                return Err(format!(
                    "expected transcriber group after `=>` in `macro_rules! {name}`"
                ));
            };
            i += 1;
            if is_punct(&tokens, i, ';') {
                i += 1;
            } else if i < tokens.len() {
                return Err(format!(
                    "expected `;` between arms of `macro_rules! {name}`"
                ));
            }
            let matcher = parse_matcher(pat_group.stream())
                .map_err(|msg| format!("in `macro_rules! {name}`: {msg}"))?;
            arms.push(MacroArm {
                matcher,
                body: body_group.stream(),
            });
        }
        Ok(Self { name, arms })
    }

    pub fn expand_with_budget(
        &self,
        input: &TokenStream,
        budget: &mut MacroBudget,
    ) -> Result<TokenStream, String> {
        budget.charge_step(&self.name)?;
        for arm in &self.arms {
            let mut bindings = Bindings::new();
            let mut fatal: Option<String> = None;
            let matched = |stream: ParseStream<'_>| -> syn::Result<()> {
                let mut cx = MatchCx {
                    name: &self.name,
                    budget,
                    fatal: &mut fatal,
                    depth: 0,
                };
                match_seq(&arm.matcher, stream, &mut bindings, &mut cx)?;
                if stream.is_empty() {
                    Ok(())
                } else {
                    Err(stream.error("trailing tokens"))
                }
            };
            let res = matched.parse2(input.clone());
            if let Some(err) = fatal {
                return Err(err);
            }
            if res.is_ok() {
                return transcribe(&arm.body, &bindings, &self.name, budget, 0)
                    .map_err(|msg| format!("while expanding `{}!`: {msg}", self.name));
            }
        }
        Err(format!(
            "no rules expected the tokens in invocation of `{}!`",
            self.name
        ))
    }

    pub fn expand_items_with_budget(
        &self,
        input: &TokenStream,
        budget: &mut MacroBudget,
    ) -> Result<Vec<syn::Item>, String> {
        let tokens = self.expand_with_budget(input, budget)?;
        syn::parse2::<syn::File>(tokens)
            .map(|f| f.items)
            .map_err(|e| format!("expansion of `{}!` is not a list of items: {e}", self.name))
    }

    fn expand(&self, input: &TokenStream) -> Result<TokenStream, String> {
        let mut budget = MacroBudget::default();
        self.expand_with_budget(input, &mut budget)
    }
}

fn is_punct(tokens: &[TokenTree], index: usize, ch: char) -> bool {
    matches!(tokens.get(index), Some(TokenTree::Punct(p)) if p.as_char() == ch)
}

fn parse_matcher(stream: TokenStream) -> Result<Vec<Matcher>, String> {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < tokens.len() {
        if is_punct(&tokens, i, '$') {
            match tokens.get(i + 1) {
                Some(TokenTree::Ident(ident)) => {
                    if !is_punct(&tokens, i + 2, ':') {
                        return Err(format!("expected `:` after `${ident}` in matcher"));
                    }
                    let Some(TokenTree::Ident(frag_ident)) = tokens.get(i + 3) else {
                        return Err(format!("expected fragment specifier after `${ident}:`"));
                    };
                    let frag_name = frag_ident.to_string();
                    let Some(frag) = FragSpec::from_name(&frag_name) else {
                        return Err(format!("unsupported fragment specifier `:{frag_name}`"));
                    };
                    out.push(Matcher::Var {
                        name: ident.to_string(),
                        frag,
                    });
                    i += 4;
                    continue;
                }
                Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis => {
                    let inner = parse_matcher(group.stream())?;
                    i += 2;
                    let (sep, kind, consumed) = parse_rep_suffix(&tokens, i)?;
                    i += consumed;
                    out.push(Matcher::Repeat { inner, sep, kind });
                    continue;
                }
                _ => {}
            }
        }
        match &tokens[i] {
            TokenTree::Group(group) => {
                let inner = parse_matcher(group.stream())?;
                out.push(Matcher::Group {
                    delim: group.delimiter(),
                    inner,
                });
            }
            other => out.push(Matcher::Literal(other.clone())),
        }
        i += 1;
    }
    Ok(out)
}

fn parse_rep_suffix(
    tokens: &[TokenTree],
    index: usize,
) -> Result<(Option<TokenTree>, RepKind, usize), String> {
    if let Some(kind) = rep_kind(tokens.get(index)) {
        return Ok((None, kind, 1));
    }
    if let Some(sep) = tokens.get(index)
        && let Some(kind) = rep_kind(tokens.get(index + 1))
    {
        if kind == RepKind::ZeroOrOne {
            return Err("`?` repetition cannot take a separator".into());
        }
        return Ok((Some(sep.clone()), kind, 2));
    }
    Err("expected repetition operator `*`, `+`, or `?`".into())
}

fn rep_kind(tt: Option<&TokenTree>) -> Option<RepKind> {
    match tt {
        Some(TokenTree::Punct(p)) => match p.as_char() {
            '*' => Some(RepKind::ZeroOrMore),
            '+' => Some(RepKind::OneOrMore),
            '?' => Some(RepKind::ZeroOrOne),
            _ => None,
        },
        _ => None,
    }
}

fn collect_var_names(matchers: &[Matcher], out: &mut Vec<String>) {
    for m in matchers {
        match m {
            Matcher::Var { name, .. } => {
                if !out.contains(name) {
                    out.push(name.clone());
                }
            }
            Matcher::Repeat { inner, .. } | Matcher::Group { inner, .. } => {
                collect_var_names(inner, out);
            }
            Matcher::Literal(_) => {}
        }
    }
}

struct MatchCx<'a> {
    name: &'a str,
    budget: &'a mut MacroBudget,
    fatal: &'a mut Option<String>,
    depth: u32,
}

fn match_seq(
    matchers: &[Matcher],
    input: ParseStream<'_>,
    bindings: &mut Bindings,
    cx: &mut MatchCx<'_>,
) -> syn::Result<()> {
    for m in matchers {
        match_one(m, input, bindings, cx)?;
    }
    Ok(())
}

fn match_one(
    matcher: &Matcher,
    input: ParseStream<'_>,
    bindings: &mut Bindings,
    cx: &mut MatchCx<'_>,
) -> syn::Result<()> {
    if cx.fatal.is_some() {
        return Err(input.error("macro expansion aborted"));
    }
    if let Err(msg) = cx.budget.enter_depth(cx.depth, cx.name) {
        *cx.fatal = Some(msg);
        return Err(input.error("macro matcher recursion limit exceeded"));
    }
    match matcher {
        Matcher::Var { name, frag } => {
            let ts = frag.parse_fragment(input)?;
            bindings.insert(name.clone(), Binding::Single(ts));
            Ok(())
        }
        Matcher::Group { delim, inner } => {
            let content = parse_delimited(input, *delim)?;
            cx.depth += 1;
            let res = match_seq(inner, &content, bindings, cx);
            cx.depth -= 1;
            res?;
            if !content.is_empty() {
                return Err(content.error("unexpected trailing tokens in group"));
            }
            Ok(())
        }
        Matcher::Literal(expected) => match_literal(expected, input),
        Matcher::Repeat { inner, sep, kind } => {
            let mut names = Vec::new();
            collect_var_names(inner, &mut names);
            let mut collected: BTreeMap<String, Vec<Binding>> =
                names.iter().map(|n| (n.clone(), Vec::new())).collect();
            let mut count = 0usize;
            loop {
                if *kind == RepKind::ZeroOrOne && count == 1 {
                    break;
                }
                if let Err(msg) = cx.budget.charge_step(cx.name) {
                    *cx.fatal = Some(msg);
                    return Err(input.error("macro expansion step budget exceeded"));
                }
                let fork = input.fork();
                let cursor_before = fork.cursor();
                if count > 0
                    && let Some(sep_tt) = sep
                    && match_literal(sep_tt, &fork).is_err()
                {
                    break;
                }
                let mut iter_bindings = Bindings::new();
                cx.depth += 1;
                let res = match_seq(inner, &fork, &mut iter_bindings, cx);
                cx.depth -= 1;
                if res.is_err() {
                    if cx.fatal.is_some() {
                        return Err(input.error("macro expansion aborted"));
                    }
                    break;
                }
                if *kind != RepKind::ZeroOrOne && fork.cursor() == cursor_before {
                    *cx.fatal = Some(format!(
                        "zero-progress repetition in `{}!` matched empty input without advancing",
                        cx.name
                    ));
                    return Err(input.error("zero-progress repetition"));
                }
                syn::parse::discouraged::Speculative::advance_to(input, &fork);
                for name in &names {
                    let val = iter_bindings
                        .remove(name)
                        .unwrap_or_else(|| Binding::Single(TokenStream::new()));
                    collected.get_mut(name).expect("key").push(val);
                }
                count += 1;
            }
            if *kind == RepKind::OneOrMore && count == 0 {
                return Err(input.error("expected at least one repetition"));
            }
            for (name, vals) in collected {
                bindings.insert(name, Binding::Seq(vals));
            }
            Ok(())
        }
    }
}

fn parse_delimited<'a>(input: ParseStream<'a>, delim: Delimiter) -> syn::Result<ParseBuffer<'a>> {
    let content;
    match delim {
        Delimiter::Parenthesis => {
            let _ = syn::parenthesized!(content in input);
        }
        Delimiter::Bracket => {
            let _ = syn::bracketed!(content in input);
        }
        Delimiter::Brace => {
            let _ = syn::braced!(content in input);
        }
        Delimiter::None => {
            return Err(input.error("unexpected none-delimited group in matcher"));
        }
    }
    Ok(content)
}

fn match_literal(expected: &TokenTree, input: ParseStream<'_>) -> syn::Result<()> {
    match expected {
        TokenTree::Ident(exp) => {
            let got = Ident::parse_any(input)?;
            if got == *exp {
                Ok(())
            } else {
                Err(syn::Error::new(got.span(), format!("expected `{exp}`")))
            }
        }
        TokenTree::Punct(exp) => {
            let got: Punct = input.parse()?;
            if got.as_char() == exp.as_char() {
                Ok(())
            } else {
                Err(syn::Error::new(
                    got.span(),
                    format!("expected `{}`", exp.as_char()),
                ))
            }
        }
        TokenTree::Literal(exp) => {
            let got: proc_macro2::Literal = input.parse()?;
            if got.to_string() == exp.to_string() {
                Ok(())
            } else {
                Err(syn::Error::new(got.span(), format!("expected `{exp}`")))
            }
        }
        TokenTree::Group(_) => Err(input.error("unexpected group literal in matcher")),
    }
}

fn transcribe(
    body: &TokenStream,
    bindings: &Bindings,
    macro_name: &str,
    budget: &mut MacroBudget,
    depth: u32,
) -> Result<TokenStream, String> {
    budget.enter_depth(depth, macro_name)?;
    let tokens: Vec<TokenTree> = body.clone().into_iter().collect();
    let mut out = TokenStream::new();
    let mut i = 0;
    while i < tokens.len() {
        if is_punct(&tokens, i, '$') {
            match tokens.get(i + 1) {
                Some(TokenTree::Ident(ident)) => {
                    let name = ident.to_string();
                    if name == "crate" {
                        budget.charge_tokens(1, macro_name)?;
                        out.extend([TokenTree::Ident(Ident::new("crate", ident.span()))]);
                        i += 2;
                        continue;
                    }
                    if let Some(binding) = bindings.get(&name) {
                        match binding {
                            Binding::Single(ts) => {
                                budget.charge_token_stream(ts, macro_name)?;
                                out.extend(ts.clone());
                            }
                            Binding::Seq(_) => {
                                return Err(format!(
                                    "variable `${name}` is still repeating at this depth"
                                ));
                            }
                        }
                        i += 2;
                        continue;
                    }
                    // Not a bound metavariable (e.g., `$ model.field` inside `ui!`):
                    // preserve verbatim.
                }
                Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis => {
                    if let Ok((sep, _kind, consumed)) = parse_rep_suffix(&tokens, i + 2) {
                        let inner_stream = group.stream();
                        let len = repetition_len(&inner_stream, bindings)?;
                        for idx in 0..len {
                            budget.charge_step(macro_name)?;
                            if idx > 0
                                && let Some(sep_tt) = &sep
                            {
                                budget.charge_tokens(1, macro_name)?;
                                out.extend([sep_tt.clone()]);
                            }
                            let child = slice_bindings(bindings, idx);
                            out.extend(transcribe(
                                &inner_stream,
                                &child,
                                macro_name,
                                budget,
                                depth + 1,
                            )?);
                        }
                        i += 2 + consumed;
                        continue;
                    }
                }
                _ => {}
            }
        }
        match &tokens[i] {
            TokenTree::Group(group) => {
                budget.charge_tokens(1, macro_name)?;
                let inner = transcribe(&group.stream(), bindings, macro_name, budget, depth + 1)?;
                let mut rebuilt = Group::new(group.delimiter(), inner);
                rebuilt.set_span(group.span());
                out.extend([TokenTree::Group(rebuilt)]);
            }
            TokenTree::Punct(p) => {
                budget.charge_tokens(1, macro_name)?;
                // Keep punctuation spacing intact.
                let mut punct = Punct::new(p.as_char(), p.spacing());
                punct.set_span(p.span());
                out.extend([TokenTree::Punct(punct)]);
            }
            other => {
                budget.charge_tokens(1, macro_name)?;
                out.extend([other.clone()]);
            }
        }
        i += 1;
    }
    Ok(out)
}

fn repetition_len(stream: &TokenStream, bindings: &Bindings) -> Result<usize, String> {
    let mut found: Option<usize> = None;
    scan_repetition_len(stream, bindings, &mut found)?;
    found.ok_or_else(|| "repetition in macro body does not reference any repeated variable".into())
}

fn scan_repetition_len(
    stream: &TokenStream,
    bindings: &Bindings,
    found: &mut Option<usize>,
) -> Result<(), String> {
    let tokens: Vec<TokenTree> = stream.clone().into_iter().collect();
    let mut i = 0;
    while i < tokens.len() {
        if is_punct(&tokens, i, '$') {
            match tokens.get(i + 1) {
                Some(TokenTree::Ident(ident)) => {
                    let name = ident.to_string();
                    if let Some(Binding::Seq(seq)) = bindings.get(&name) {
                        if let Some(prev) = *found {
                            if prev != seq.len() {
                                return Err(format!(
                                    "meta-variable `${name}` repeats {} times, expected {prev}",
                                    seq.len()
                                ));
                            }
                        } else {
                            *found = Some(seq.len());
                        }
                    }
                    i += 2;
                    continue;
                }
                Some(TokenTree::Group(group)) => {
                    scan_repetition_len(&group.stream(), bindings, found)?;
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        if let TokenTree::Group(group) = &tokens[i] {
            scan_repetition_len(&group.stream(), bindings, found)?;
        }
        i += 1;
    }
    Ok(())
}

fn slice_bindings(bindings: &Bindings, index: usize) -> Bindings {
    let mut child = Bindings::new();
    for (name, binding) in bindings {
        match binding {
            Binding::Single(ts) => {
                child.insert(name.clone(), Binding::Single(ts.clone()));
            }
            Binding::Seq(seq) => {
                if let Some(elem) = seq.get(index) {
                    child.insert(name.clone(), elem.clone());
                }
            }
        }
    }
    child
}

#[derive(Clone, Debug, Default)]
pub struct MacroTable {
    defs: BTreeMap<String, MacroDef>,
}

impl MacroTable {
    pub fn insert(&mut self, def: MacroDef) {
        self.defs.insert(def.name.clone(), def);
    }

    pub fn extend_from(&mut self, other: &MacroTable) {
        for (name, def) in &other.defs {
            self.defs.insert(name.clone(), def.clone());
        }
    }

    pub fn get(&self, name: &str) -> Option<&MacroDef> {
        self.defs.get(name)
    }

    pub fn expand(&self, name: &str, input: &TokenStream) -> Result<TokenStream, String> {
        let Some(def) = self.defs.get(name) else {
            return Err(format!("unknown macro `{name}!`"));
        };
        def.expand(input)
    }

    pub fn expand_with_budget(
        &self,
        name: &str,
        input: &TokenStream,
        budget: &mut MacroBudget,
    ) -> Result<TokenStream, String> {
        let Some(def) = self.defs.get(name) else {
            return Err(format!("unknown macro `{name}!`"));
        };
        def.expand_with_budget(input, budget)
    }

    pub fn expand_items(&self, name: &str, input: &TokenStream) -> Result<Vec<syn::Item>, String> {
        let tokens = self.expand(name, input)?;
        syn::parse2::<syn::File>(tokens)
            .map(|f| f.items)
            .map_err(|e| format!("expansion of `{name}!` is not a list of items: {e}"))
    }

    pub fn expand_items_with_budget(
        &self,
        name: &str,
        input: &TokenStream,
        budget: &mut MacroBudget,
    ) -> Result<Vec<syn::Item>, String> {
        let tokens = self.expand_with_budget(name, input, budget)?;
        syn::parse2::<syn::File>(tokens)
            .map(|f| f.items)
            .map_err(|e| format!("expansion of `{name}!` is not a list of items: {e}"))
    }
}

/// Module-scoped `macro_rules!` tables plus crate-wide `#[macro_export]`
/// definitions.
#[derive(Clone, Debug, Default)]
pub struct MacroScopes {
    modules: BTreeMap<String, MacroTable>,
    exported: MacroTable,
}

impl MacroScopes {
    pub fn insert_module(&mut self, prefix: &str, table: MacroTable) {
        self.modules.insert(prefix.to_string(), table);
    }

    pub fn insert_exported(&mut self, def: MacroDef) {
        self.exported.insert(def);
    }

    pub fn exported(&self) -> &MacroTable {
        &self.exported
    }

    pub fn module_table(&self, prefix: &str) -> Option<&MacroTable> {
        self.modules.get(prefix)
    }

    /// Resolve a macro invocation path from module `module_prefix` (`""` for crate root).
    pub fn resolve(&self, module_prefix: &str, path: &syn::Path) -> Option<&MacroDef> {
        let segs: Vec<String> = path
            .segments
            .iter()
            .map(|s| s.ident.unraw().to_string())
            .collect();
        let (name, mod_segs) = segs.split_last()?;
        if mod_segs.is_empty() && path.leading_colon.is_none() {
            return self
                .modules
                .get(module_prefix)
                .and_then(|t| t.get(name))
                .or_else(|| self.exported.get(name));
        }
        let target = resolve_mod_prefix(module_prefix, mod_segs)?;
        if target.is_empty() {
            self.exported
                .get(name)
                .or_else(|| self.modules.get("").and_then(|t| t.get(name)))
        } else {
            self.modules.get(&target).and_then(|t| t.get(name))
        }
    }

    /// Resolve a macro invocation path during textual item expansion where the
    /// current module's `scope` is still being built.
    pub fn resolve_in_scope<'a>(
        &'a self,
        current_scope: &'a MacroTable,
        module_prefix: &str,
        path: &syn::Path,
    ) -> Option<&'a MacroDef> {
        let segs: Vec<String> = path
            .segments
            .iter()
            .map(|s| s.ident.unraw().to_string())
            .collect();
        let (name, mod_segs) = segs.split_last()?;
        if mod_segs.is_empty() && path.leading_colon.is_none() {
            return current_scope.get(name).or_else(|| self.exported.get(name));
        }
        let target = resolve_mod_prefix(module_prefix, mod_segs)?;
        if target == module_prefix {
            return current_scope.get(name).or_else(|| {
                (target.is_empty())
                    .then(|| self.exported.get(name))
                    .flatten()
            });
        }
        if target.is_empty() {
            self.exported
                .get(name)
                .or_else(|| self.modules.get("").and_then(|t| t.get(name)))
        } else {
            self.modules.get(&target).and_then(|t| t.get(name))
        }
    }
}

fn resolve_mod_prefix(current: &str, segs: &[String]) -> Option<String> {
    let mut parts: Vec<String> = if current.is_empty() {
        Vec::new()
    } else {
        current.split("::").map(ToString::to_string).collect()
    };
    let mut idx = 0;
    if let Some(first) = segs.first() {
        match first.as_str() {
            "crate" => {
                parts.clear();
                idx = 1;
            }
            "self" => {
                idx = 1;
            }
            _ => {}
        }
    }
    while idx < segs.len() {
        match segs[idx].as_str() {
            "super" => {
                parts.pop()?;
            }
            "self" => {}
            seg => parts.push(seg.to_string()),
        }
        idx += 1;
    }
    Some(parts.join("::"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(src: &str) -> MacroTable {
        let file = syn::parse_file(src).expect("parse");
        let mut table = MacroTable::default();
        for item in file.items {
            if let syn::Item::Macro(m) = item
                && m.mac.path.is_ident("macro_rules")
            {
                let name = m.ident.expect("ident").to_string();
                let def = MacroDef::parse(name, &m.mac.tokens).expect("macro def");
                table.insert(def);
            }
        }
        table
    }

    #[test]
    fn expands_expr_and_precedence() {
        let t = table(
            r#"
            macro_rules! double {
                ($x:expr) => { $x * 2 };
            }
            "#,
        );
        let tokens = t.expand("double", &quote::quote!(1 + 2)).expect("expand");
        let expr: syn::Expr = syn::parse2(tokens).expect("expr");
        // The LHS of `*` must be a grouped `1 + 2`, not `1 + (2 * 2)`.
        let syn::Expr::Binary(bin) = expr else {
            panic!("expected binary expr");
        };
        assert!(matches!(bin.op, syn::BinOp::Mul(_)));
        assert!(matches!(*bin.left, syn::Expr::Group(_)));
    }

    #[test]
    fn expands_items_with_repetitions_and_multiple_arms() {
        let t = table(
            r#"
            macro_rules! make_consts {
                () => {};
                ($($name:ident = $val:expr),+ $(,)?) => {
                    $(pub const $name: i32 = $val;)+
                };
            }
            "#,
        );
        let empty = t
            .expand_items("make_consts", &quote::quote!())
            .expect("empty");
        assert!(empty.is_empty());

        let items = t
            .expand_items("make_consts", &quote::quote!(A = 1, B = 2 + 3,))
            .expect("items");
        assert_eq!(items.len(), 2);
        assert!(matches!(&items[0], syn::Item::Const(c) if c.ident == "A"));
        assert!(matches!(&items[1], syn::Item::Const(c) if c.ident == "B"));
    }

    #[test]
    fn preserves_unbound_dollar_in_ui_macro() {
        let t = table(
            r#"
            macro_rules! badge {
                ($name:ident, $label:expr) => {
                    #[compose(export)]
                    pub fn $name(s: model!(State)) {
                        ui! {
                            Column () {
                                Text ($label)
                                Text ($ s.value)
                            }
                        }
                    }
                };
            }
            "#,
        );
        let items = t
            .expand_items("badge", &quote::quote!(hero, "hello"))
            .expect("expand");
        assert_eq!(items.len(), 1);
        let rendered = quote::quote!(#(#items)*).to_string();
        assert!(rendered.contains("$ s . value"), "{rendered}");
        assert!(rendered.contains("\"hello\""), "{rendered}");
    }

    #[test]
    fn rejects_zero_progress_vis_and_optional_repetitions() {
        let t = table(
            r#"
            macro_rules! loop_vis {
                ($($v:vis)*) => {};
            }
            macro_rules! opt_rep {
                ($( $($x:ident)? )*) => {};
            }
            "#,
        );
        let err_vis = t
            .expand("loop_vis", &quote::quote!())
            .expect_err("zero-progress vis* must fail cleanly");
        assert!(
            err_vis.contains("zero-progress"),
            "expected zero-progress error, got: {err_vis}"
        );

        let err_vis_pub = t
            .expand("loop_vis", &quote::quote!(pub))
            .expect_err("zero-progress vis* after pub must fail cleanly");
        assert!(
            err_vis_pub.contains("zero-progress"),
            "expected zero-progress error, got: {err_vis_pub}"
        );

        let err_opt = t
            .expand("opt_rep", &quote::quote!())
            .expect_err("zero-progress optional-in-rep must fail cleanly");
        assert!(
            err_opt.contains("zero-progress"),
            "expected zero-progress error, got: {err_opt}"
        );

        let err_opt_nonempty = t
            .expand("opt_rep", &quote::quote!(a b))
            .expect_err("zero-progress optional-in-rep at EOF must fail cleanly");
        assert!(
            err_opt_nonempty.contains("zero-progress"),
            "expected zero-progress error, got: {err_opt_nonempty}"
        );
    }

    #[test]
    fn enforces_shared_step_and_token_budgets() {
        let t = table(
            r#"
            macro_rules! dup {
                ($($x:tt)*) => { $($x)* $($x)* };
            }
            "#,
        );
        let mut budget = MacroBudget {
            max_depth: 16,
            max_steps: 64,
            max_emitted_tokens: 20,
            steps: 0,
            emitted_tokens: 0,
        };
        let mut tokens = quote::quote!(a b c);
        let mut hit = None;
        for _ in 0..10 {
            match t.expand_with_budget("dup", &tokens, &mut budget) {
                Ok(next) => tokens = next,
                Err(err) => {
                    hit = Some(err);
                    break;
                }
            }
        }
        let err = hit.expect("shared token budget must stop exponential blowup");
        assert!(
            err.contains("token budget"),
            "expected token budget error, got: {err}"
        );
    }
}
