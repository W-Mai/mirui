//! Iterator values held in a local: `let it = v.iter().filter(..);`
//! consumed once later in the same block (`for x in it`, `it.count()`,
//! `a.zip(it)`). Iterators are lazy, so the chain is written out where it
//! is consumed and expanded there like any other chain.
//!
//! Only when nothing in between can change what the chain reads: no local
//! it names is assigned in between, the use is not inside a closure or a
//! loop body (which would consume it more than once), and the name is not
//! rebound or used in a macro.

use syn::ext::IdentExt;
use syn::visit::Visit;
use syn::visit_mut::VisitMut;

use super::expr::FnCx;
use super::iter::{ADAPTERS, SOURCES, TERMINALS};

impl FnCx<'_, '_> {
    /// `stmts` with each iterator local consumed once written out at its
    /// use; `None` when there is none.
    pub(crate) fn inline_iterator_lets(&self, stmts: &[syn::Stmt]) -> Option<Vec<syn::Stmt>> {
        let mut out: Option<Vec<syn::Stmt>> = None;
        let mut i = 0;
        loop {
            let cur = out.as_deref().unwrap_or(stmts);
            if i >= cur.len() {
                break;
            }
            if let Some(next) = inline_at(cur, i) {
                out = Some(next);
                // The statement at `i` is now the next one.
                continue;
            }
            i += 1;
        }
        out
    }
}

/// Inline the local declared by `stmts[i]`, if it is an iterator consumed once.
fn inline_at(stmts: &[syn::Stmt], i: usize) -> Option<Vec<syn::Stmt>> {
    let syn::Stmt::Local(local) = &stmts[i] else {
        return None;
    };
    let syn::Pat::Ident(pi) = &local.pat else {
        return None;
    };
    if pi.by_ref.is_some() || pi.subpat.is_some() {
        return None;
    }
    let init = local.init.as_ref()?;
    if init.diverge.is_some() || !is_chain(&init.expr) {
        return None;
    }
    let name = pi.ident.unraw().to_string();
    let rest = &stmts[i + 1..];
    let mut uses = Uses {
        name: &name,
        barrier: 0,
        good: 0,
        bad: false,
    };
    let mut at = None;
    for (k, s) in rest.iter().enumerate() {
        let before = uses.good;
        uses.visit_stmt(s);
        if uses.good != before && at.is_none() {
            at = Some(k);
        }
    }
    let at = at?;
    if uses.bad || uses.good != 1 {
        return None;
    }
    // Locals the chain reads must keep their values up to the use.
    let mut read = Names(Vec::new());
    read.visit_expr(&init.expr);
    let mut assigned = Assigned {
        names: &read.0,
        hit: false,
    };
    for s in &rest[..=at] {
        assigned.visit_stmt(s);
    }
    if assigned.hit {
        return None;
    }
    let mut out = stmts[..i].to_vec();
    // The chain borrows its source from here to the use, as the iterator
    // would: a generated local holds that borrow for the borrow checker.
    let held = source_place(&init.expr).map(|place| {
        let held = quote::format_ident!("__mir_held_{}", name);
        let at = syn::spanned::Spanned::span(&init.expr);
        out.push(syn::parse_quote_spanned!(at=> let #held = &#place;));
        held
    });
    let value: syn::Expr = syn::Expr::Paren(syn::ExprParen {
        attrs: Vec::new(),
        paren_token: Default::default(),
        expr: init.expr.clone(),
    });
    for (k, s) in rest.iter().enumerate() {
        if k == at
            && let Some(held) = &held
        {
            out.push(syn::parse_quote!(let _ = &#held;));
        }
        let mut s = s.clone();
        Replace {
            name: &name,
            value: &value,
        }
        .visit_stmt_mut(&mut s);
        out.push(s);
    }
    Some(out)
}

fn single_ident(e: &syn::Expr) -> Option<String> {
    match e {
        syn::Expr::Paren(p) => single_ident(&p.expr),
        syn::Expr::Group(g) => single_ident(&g.expr),
        syn::Expr::Path(p) if p.qself.is_none() && p.path.segments.len() == 1 => {
            let seg = &p.path.segments[0];
            seg.arguments
                .is_none()
                .then(|| seg.ident.unraw().to_string())
        }
        _ => None,
    }
}

fn tokens_name(tokens: &proc_macro2::TokenStream, name: &str) -> bool {
    tokens.clone().into_iter().any(|t| match t {
        proc_macro2::TokenTree::Ident(i) => i.unraw() == name,
        proc_macro2::TokenTree::Group(g) => tokens_name(&g.stream(), name),
        _ => false,
    })
}

/// Counts the uses of `name` that consume it once, and notes any other.
struct Uses<'n> {
    name: &'n str,
    /// Closures and loop bodies entered.
    barrier: u32,
    good: u32,
    bad: bool,
}

impl Uses<'_> {
    fn is_name(&self, e: &syn::Expr) -> bool {
        single_ident(e).is_some_and(|n| n == self.name)
    }

    fn consume(&mut self) {
        if self.barrier == 0 {
            self.good += 1;
        } else {
            self.bad = true;
        }
    }
}

impl<'ast> Visit<'ast> for Uses<'_> {
    fn visit_expr(&mut self, e: &'ast syn::Expr) {
        match e {
            syn::Expr::ForLoop(f) => {
                if self.is_name(&f.expr) {
                    self.consume();
                } else {
                    self.visit_expr(&f.expr);
                }
                self.visit_pat(&f.pat);
                self.barrier += 1;
                self.visit_block(&f.body);
                self.barrier -= 1;
            }
            syn::Expr::MethodCall(m) => {
                let method = m.method.unraw().to_string();
                if self.is_name(&m.receiver)
                    && (ADAPTERS.contains(&method.as_str()) || TERMINALS.contains(&method.as_str()))
                {
                    self.consume();
                } else {
                    self.visit_expr(&m.receiver);
                }
                for a in &m.args {
                    if matches!(method.as_str(), "chain" | "zip") && self.is_name(a) {
                        self.consume();
                    } else {
                        self.visit_expr(a);
                    }
                }
            }
            syn::Expr::Closure(_) | syn::Expr::While(_) | syn::Expr::Loop(_) => {
                self.barrier += 1;
                syn::visit::visit_expr(self, e);
                self.barrier -= 1;
            }
            _ if self.is_name(e) => self.bad = true,
            _ => syn::visit::visit_expr(self, e),
        }
    }

    fn visit_pat_ident(&mut self, p: &'ast syn::PatIdent) {
        if p.ident.unraw() == self.name {
            self.bad = true;
        }
        syn::visit::visit_pat_ident(self, p);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        if tokens_name(&m.tokens, self.name) {
            self.bad = true;
        }
    }

    fn visit_item(&mut self, _: &'ast syn::Item) {}
}

/// Single-segment names an expression reads.
struct Names(Vec<String>);

impl<'ast> Visit<'ast> for Names {
    fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
        if p.qself.is_none()
            && let Some(first) = p.path.segments.first()
        {
            self.0.push(first.ident.unraw().to_string());
        }
        syn::visit::visit_expr_path(self, p);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        for t in m.tokens.clone() {
            if let proc_macro2::TokenTree::Ident(i) = t {
                self.0.push(i.unraw().to_string());
            }
        }
    }
}

/// Whether any of `names` is assigned or mutably borrowed.
struct Assigned<'n> {
    names: &'n [String],
    hit: bool,
}

impl Assigned<'_> {
    fn place(&mut self, e: &syn::Expr) {
        let mut cur = e;
        loop {
            match cur {
                syn::Expr::Field(f) => cur = &f.base,
                syn::Expr::Index(i) => cur = &i.expr,
                syn::Expr::Paren(p) => cur = &p.expr,
                syn::Expr::Unary(u) if matches!(u.op, syn::UnOp::Deref(_)) => cur = &u.expr,
                _ => break,
            }
        }
        if single_ident(cur).is_some_and(|n| self.names.contains(&n)) {
            self.hit = true;
        }
    }
}

impl<'ast> Visit<'ast> for Assigned<'_> {
    fn visit_expr(&mut self, e: &'ast syn::Expr) {
        match e {
            syn::Expr::Assign(a) => self.place(&a.left),
            syn::Expr::Binary(b)
                if matches!(
                    b.op,
                    syn::BinOp::AddAssign(_)
                        | syn::BinOp::SubAssign(_)
                        | syn::BinOp::MulAssign(_)
                        | syn::BinOp::DivAssign(_)
                        | syn::BinOp::RemAssign(_)
                        | syn::BinOp::BitXorAssign(_)
                        | syn::BinOp::BitAndAssign(_)
                        | syn::BinOp::BitOrAssign(_)
                        | syn::BinOp::ShlAssign(_)
                        | syn::BinOp::ShrAssign(_)
                ) =>
            {
                self.place(&b.left)
            }
            syn::Expr::Reference(r) if r.mutability.is_some() => self.place(&r.expr),
            _ => {}
        }
        syn::visit::visit_expr(self, e);
    }

    fn visit_item(&mut self, _: &'ast syn::Item) {}
}

/// Replace the uses of `name` by `value`.
struct Replace<'n> {
    name: &'n str,
    value: &'n syn::Expr,
}

impl VisitMut for Replace<'_> {
    fn visit_expr_mut(&mut self, e: &mut syn::Expr) {
        if single_ident(e).is_some_and(|n| n == self.name) {
            *e = self.value.clone();
            return;
        }
        syn::visit_mut::visit_expr_mut(self, e);
    }

    fn visit_item_mut(&mut self, _: &mut syn::Item) {}
}

/// The place a chain's source borrows (`v` in `v.iter().map(..)`), when it
/// is a local or a field of one.
fn source_place(e: &syn::Expr) -> Option<syn::Expr> {
    let mut cur = e;
    let (recv, source) = loop {
        match cur {
            syn::Expr::Paren(p) => cur = &p.expr,
            syn::Expr::Group(g) => cur = &g.expr,
            syn::Expr::MethodCall(m) => {
                let name = m.method.unraw().to_string();
                if SOURCES.contains(&name.as_str()) {
                    break (&*m.receiver, name);
                }
                cur = &m.receiver;
            }
            _ => return None,
        }
    };
    // `v.into_iter()` moves `v` rather than borrowing it.
    let recv = match recv {
        syn::Expr::Reference(r) => &*r.expr,
        _ if source == "into_iter" => return None,
        r => r,
    };
    let mut p = recv;
    loop {
        match p {
            syn::Expr::Field(f) => p = &f.base,
            syn::Expr::Paren(x) => p = &x.expr,
            syn::Expr::Path(_) if single_ident(p).is_some() => return Some(recv.clone()),
            _ => return None,
        }
    }
}

/// Whether `e` builds an iterator: a source call (`v.iter()`), or a
/// range, followed by adapters, with nothing consuming it.
fn is_chain(e: &syn::Expr) -> bool {
    let mut names = Vec::new();
    let mut cur = e;
    loop {
        match cur {
            syn::Expr::Paren(p) => cur = &p.expr,
            syn::Expr::Group(g) => cur = &g.expr,
            syn::Expr::MethodCall(m) => {
                let name = m.method.unraw().to_string();
                if SOURCES.contains(&name.as_str()) {
                    return true;
                }
                if !ADAPTERS.contains(&name.as_str()) {
                    return false;
                }
                names.push(name);
                cur = &m.receiver;
            }
            syn::Expr::Range(_) => return !names.is_empty(),
            _ => return false,
        }
    }
}
