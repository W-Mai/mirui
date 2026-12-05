//! Error recovery in function bodies: what is not reported again once an
//! error was.

use super::expr::FnCx;

impl FnCx<'_, '_> {
    /// Lower the arguments of a call that already failed, for their own
    /// errors. A closure literal is skipped: its parameter types are
    /// unknown, so its body would only report follow-on errors.
    pub(crate) fn discard_args<'e>(&mut self, args: impl IntoIterator<Item = &'e syn::Expr>) {
        for a in args {
            if matches!(a, syn::Expr::Closure(_)) {
                continue;
            }
            let _ = self.expr(a, None);
        }
    }

    /// `true` once this body reported an error. As in rustc, a type left
    /// unknown is then not reported again as "type annotations needed": it
    /// is almost always the error's consequence.
    pub(crate) fn tainted(&self) -> bool {
        self.cx.diags.error_count() > self.errors_before
    }
}
