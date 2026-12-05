//! Byte strings and the file-including macros: `b".."` is a
//! `&'static [u8; N]`, `include_bytes!` likewise, and `include_str!` a
//! `&'static str`, each written out as the equivalent literal.

use crate::diag::{Span, codes};
use crate::thir::*;

use super::expr::{FnCx, err_expr, mk};

impl FnCx<'_, '_> {
    /// `&[b0, b1, ..]` for the bytes of a byte string.
    pub(crate) fn byte_string(
        &mut self,
        bytes: &[u8],
        at: proc_macro2::Span,
        expected: Option<&Ty>,
    ) -> Expr {
        let elems = bytes
            .iter()
            .map(|b| syn::LitInt::new(&format!("{b}u8"), at));
        let e: syn::Expr = if bytes.is_empty() {
            syn::parse_quote_spanned!(at=> &[0u8; 0])
        } else {
            syn::parse_quote_spanned!(at=> &[#(#elems),*])
        };
        self.expr(&e, expected)
    }

    /// `include_str!("path")` / `include_bytes!("path")`, read when the
    /// crate was built.
    pub(crate) fn include_macro(
        &mut self,
        mac: &syn::Macro,
        name: &str,
        expected: Option<&Ty>,
        span: Span,
    ) -> Expr {
        let Some(rel) = crate::hir::include::include_path(mac) else {
            self.error(
                codes::MACRO_EXPANSION,
                span,
                format!("`{name}!` takes a string literal path"),
            );
            return err_expr(span);
        };
        let Some(Some(bytes)) = self.cx.krate.includes.get(&(self.file, rel.clone())) else {
            self.error(
                codes::MACRO_EXPANSION,
                span,
                format!("couldn't read `{rel}` relative to this source file"),
            );
            return err_expr(span);
        };
        let bytes = bytes.clone();
        if name == "include_bytes" {
            let at = syn::spanned::Spanned::span(mac);
            return self.byte_string(&bytes, at, expected);
        }
        match String::from_utf8(bytes) {
            Ok(text) => mk(
                ExprKind::Lit(Lit::Str(text)),
                Ty::Ref(false, Box::new(Ty::Str)),
                span,
            ),
            Err(_) => {
                self.error(
                    codes::MACRO_EXPANSION,
                    span,
                    format!("`{rel}` wasn't a utf-8 file"),
                );
                err_expr(span)
            }
        }
    }
}
