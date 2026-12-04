//! Panic-site scan for `#[mirui::native]` bodies.
//!
//! A native call receives its arguments from a dynamic module, so a body
//! that panics on some input lets VM data abort the host. The scan flags the
//! syntactic forms whose panic depends on a value: indexing, panicking
//! `Option`/`Result`/collection methods, division and remainder by a
//! non-literal, and the panicking macros. A flagged body needs a declared
//! precheck (`check = "..", trap = Kind`), an explicit justification
//! (`no_panic = ".."`), or `skip` with a checked counterpart exported instead.
//!
//! The scan is local: it does not follow calls into other functions, and it
//! does not flag integer overflow (wrapping in release builds).

use proc_macro2::Span;
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{BinOp, Expr, Lit};

const METHODS: &[&str] = &[
    "unwrap",
    "expect",
    "unwrap_err",
    "expect_err",
    "remove",
    "insert",
    "swap_remove",
    "swap",
    "split_at",
    "split_at_mut",
    "split_off",
    "drain",
    "copy_from_slice",
    "clone_from_slice",
    "div_euclid",
    "rem_euclid",
];

const FUNCTIONS: &[&str] = &["unwrap", "expect"];

const MACROS: &[&str] = &[
    "panic",
    "assert",
    "assert_eq",
    "assert_ne",
    "unreachable",
    "todo",
    "unimplemented",
];

#[derive(Debug, Clone)]
pub struct PanicSite {
    pub span: Span,
    pub what: String,
}

#[derive(Default)]
struct Scan {
    sites: Vec<PanicSite>,
}

impl Scan {
    fn push(&mut self, span: Span, what: impl Into<String>) {
        self.sites.push(PanicSite {
            span,
            what: what.into(),
        });
    }
}

/// A literal divisor other than integer zero cannot trap.
fn safe_divisor(expr: &Expr) -> bool {
    match expr {
        Expr::Lit(l) => match &l.lit {
            Lit::Int(i) => i.base10_parse::<u128>().is_ok_and(|v| v != 0),
            Lit::Float(_) => true,
            _ => false,
        },
        Expr::Paren(p) => safe_divisor(&p.expr),
        Expr::Group(g) => safe_divisor(&g.expr),
        _ => false,
    }
}

impl<'ast> Visit<'ast> for Scan {
    fn visit_item(&mut self, _: &'ast syn::Item) {
        // Nested items are not part of this call.
    }

    fn visit_expr_index(&mut self, e: &'ast syn::ExprIndex) {
        self.push(e.span(), "indexing");
        syn::visit::visit_expr_index(self, e);
    }

    fn visit_expr_method_call(&mut self, e: &'ast syn::ExprMethodCall) {
        let name = e.method.to_string();
        if METHODS.contains(&name.as_str()) {
            self.push(e.method.span(), format!("`.{name}()`"));
        }
        syn::visit::visit_expr_method_call(self, e);
    }

    fn visit_expr_call(&mut self, e: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*e.func
            && let Some(seg) = path.path.segments.last()
            && path.path.segments.len() > 1
            && FUNCTIONS.contains(&seg.ident.to_string().as_str())
        {
            self.push(seg.ident.span(), format!("`{}`", seg.ident));
        }
        syn::visit::visit_expr_call(self, e);
    }

    fn visit_expr_binary(&mut self, e: &'ast syn::ExprBinary) {
        if matches!(
            e.op,
            BinOp::Div(_) | BinOp::Rem(_) | BinOp::DivAssign(_) | BinOp::RemAssign(_)
        ) && !safe_divisor(&e.right)
        {
            self.push(e.op.span(), "division by a value");
        }
        syn::visit::visit_expr_binary(self, e);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        if let Some(seg) = m.path.segments.last() {
            let name = seg.ident.to_string();
            if MACROS.contains(&name.as_str()) {
                self.push(seg.ident.span(), format!("`{name}!`"));
            }
        }
    }
}

pub fn panic_sites(block: &syn::Block) -> Vec<PanicSite> {
    let mut scan = Scan::default();
    scan.visit_block(block);
    scan.sites
}

/// Rejects `block` when it holds a panic site and the item declares neither
/// a check nor a justification.
pub fn require_panic_free(
    name: &syn::Ident,
    block: &syn::Block,
    checked: bool,
    justified: bool,
) -> syn::Result<()> {
    if checked || justified {
        return Ok(());
    }
    let mut errors: Option<syn::Error> = None;
    for site in panic_sites(block) {
        let err = syn::Error::new(
            site.span,
            format!(
                "`{name}` is exported to dynamic modules and can panic on their input ({}); \
                 declare `#[native(check = \"..\", trap = Kind)]`, justify it with \
                 `#[native(no_panic = \"..\")]`, or mark it `#[native(skip)]` and export a checked counterpart",
                site.what
            ),
        );
        match &mut errors {
            Some(e) => e.combine(err),
            None => errors = Some(err),
        }
    }
    errors.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::panic_sites;

    fn kinds(src: &str) -> Vec<String> {
        let block: syn::Block = syn::parse_str(src).expect("block");
        panic_sites(&block).into_iter().map(|s| s.what).collect()
    }

    #[test]
    fn flags_every_value_dependent_panic() {
        assert_eq!(kinds("{ a[i] }"), ["indexing"]);
        assert_eq!(kinds("{ x.unwrap() }"), ["`.unwrap()`"]);
        assert_eq!(kinds("{ x.expect(\"m\") }"), ["`.expect()`"]);
        assert_eq!(kinds("{ Option::unwrap(x) }"), ["`unwrap`"]);
        assert_eq!(kinds("{ v.remove(i) }"), ["`.remove()`"]);
        assert_eq!(kinds("{ v.insert(i, x) }"), ["`.insert()`"]);
        assert_eq!(kinds("{ v.swap_remove(i) }"), ["`.swap_remove()`"]);
        assert_eq!(kinds("{ a / b }"), ["division by a value"]);
        assert_eq!(kinds("{ a % b }"), ["division by a value"]);
        assert_eq!(kinds("{ a /= b; }"), ["division by a value"]);
        assert_eq!(kinds("{ a / 0 }"), ["division by a value"]);
        assert_eq!(kinds("{ panic!(\"x\") }"), ["`panic!`"]);
        assert_eq!(kinds("{ assert!(i < n); }"), ["`assert!`"]);
        assert_eq!(kinds("{ assert_eq!(a, b); }"), ["`assert_eq!`"]);
        assert_eq!(kinds("{ unreachable!() }"), ["`unreachable!`"]);
        assert_eq!(kinds("{ todo!() }"), ["`todo!`"]);
        assert_eq!(kinds("{ let f = |v: &[u8]| v[0]; f(s) }"), ["indexing"]);
    }

    #[test]
    fn accepts_panic_free_forms() {
        assert!(kinds("{ a.get(i).copied().unwrap_or(0) }").is_empty());
        assert!(kinds("{ a / 2 + b % 16 + c / 2.0 }").is_empty());
        assert!(kinds("{ a.checked_div(b) }").is_empty());
        assert!(kinds("{ debug_assert!(a < b); a }").is_empty());
        assert!(kinds("{ fn inner(a: &[u8]) -> u8 { a[0] } 1 }").is_empty());
    }
}
