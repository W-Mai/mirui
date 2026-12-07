//! Byte strings and the file-including macros: `b".."` is a
//! `&'static [u8; N]`, `include_bytes!` likewise, and `include_str!` a
//! `&'static str`, each written out as the equivalent literal.

use crate::diag::{Span, codes};
use crate::thir::*;

use super::expr::{FnCx, err_expr, mk};

impl FnCx<'_, '_> {
    /// `&'static [u8; N]` for the bytes of a byte string or `include_bytes!`.
    pub(crate) fn byte_string(&mut self, bytes: Vec<u8>, span: Span) -> Expr {
        let Ok(len) = u32::try_from(bytes.len()) else {
            self.error(
                codes::LITERAL_OUT_OF_RANGE,
                span,
                "byte string literal is too large",
            );
            return err_expr(span);
        };
        mk(
            ExprKind::Lit(Lit::Bytes(bytes)),
            Ty::Ref(
                false,
                Box::new(Ty::Array(Box::new(Ty::Int(IntTy::U8)), len)),
            ),
            span,
        )
    }

    /// `include_str!("path")` / `include_bytes!("path")`, read when the
    /// crate was built.
    pub(crate) fn include_macro(
        &mut self,
        mac: &syn::Macro,
        name: &str,
        _expected: Option<&Ty>,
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
            return self.byte_string(bytes, span);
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
