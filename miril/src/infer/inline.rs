//! Closures that never become values: arguments of calls that already
//! failed, and other front-end recovery around closure literals.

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
}
