//! Preserve authored paths when a declaration moves into a generated child module.

use syn::visit_mut::{self, VisitMut};
use syn::{Expr, Generics, Ident, Path, Type};

pub(crate) struct ChildScope;

impl ChildScope {
    pub(crate) fn ty(original: &Type) -> Type {
        let mut ty = original.clone();
        Self.visit_type_mut(&mut ty);
        ty
    }

    pub(crate) fn expression(original: &Expr) -> Expr {
        let mut expression = original.clone();
        Self.visit_expr_mut(&mut expression);
        expression
    }

    pub(crate) fn generics(original: &Generics) -> Generics {
        let mut generics = original.clone();
        Self.visit_generics_mut(&mut generics);
        generics
    }
}

impl VisitMut for ChildScope {
    fn visit_type_path_mut(&mut self, ty: &mut syn::TypePath) {
        let segments = ty.path.segments.len();
        visit_mut::visit_type_path_mut(self, ty);
        if let Some(qself) = &mut ty.qself
            && qself.position != 0
        {
            qself.position += ty.path.segments.len() - segments;
        }
    }

    fn visit_expr_path_mut(&mut self, expression: &mut syn::ExprPath) {
        let segments = expression.path.segments.len();
        visit_mut::visit_expr_path_mut(self, expression);
        if let Some(qself) = &mut expression.qself
            && qself.position != 0
        {
            qself.position += expression.path.segments.len() - segments;
        }
    }

    fn visit_path_mut(&mut self, path: &mut Path) {
        visit_mut::visit_path_mut(self, path);
        if path.leading_colon.is_some() {
            return;
        }
        match path.segments.first_mut() {
            Some(first) if first.ident == "self" => {
                first.ident = Ident::new("super", first.ident.span());
            }
            Some(first) if first.ident == "super" => {
                path.segments.insert(0, syn::parse_quote!(super));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/child_scope.rs"]
mod tests;
