//! AST visitor that rewrites `id("foo")` / `id(foo)` lookup calls into synthetic locals.

use syn::visit_mut::{self, VisitMut};
use syn::{Expr, ExprCall, ExprLit, ExprPath, Ident, Lit};

pub struct IdRewriter<'a> {
    pub captured: &'a mut Vec<(Ident, String)>,
}

impl VisitMut for IdRewriter<'_> {
    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        if let Expr::Call(ExprCall { func, args, .. }) = expr
            && let Expr::Path(ExprPath {
                path, qself: None, ..
            }) = func.as_ref()
            && path.is_ident("id")
            && args.len() == 1
            && let Some(arg) = args.first()
            && let Some(id_str) = extract_id_arg(arg)
        {
            let var = Ident::new(
                &format!("__id_lookup_{}", self.captured.len()),
                proc_macro2::Span::call_site(),
            );
            *expr = syn::parse_quote! { #var };
            self.captured.push((var, id_str));
            return;
        }
        visit_mut::visit_expr_mut(self, expr);
    }
}

pub fn extract_id_arg(arg: &Expr) -> Option<String> {
    match arg {
        Expr::Lit(ExprLit {
            lit: Lit::Str(s), ..
        }) => Some(s.value()),
        Expr::Path(ExprPath {
            path, qself: None, ..
        }) => path.get_ident().map(|i| i.to_string()),
        _ => None,
    }
}

#[cfg(test)]
#[path = "../tests/unit/visit_id.rs"]
mod tests;
