pub(crate) use mirui_ir::visit_id::IdRewriter;

#[cfg(test)]
mod tests {
    use super::*;
    use proc_macro2::TokenStream;
    use quote::quote;
    use syn::Expr;
    use syn::visit_mut::VisitMut;

    fn rewrite(tokens: TokenStream) -> (String, Vec<String>) {
        let mut expr: Expr = syn::parse2(tokens).unwrap();
        let mut captured = Vec::new();
        IdRewriter {
            captured: &mut captured,
        }
        .visit_expr_mut(&mut expr);
        let keys = captured.into_iter().map(|(_, s)| s).collect();
        (quote!(#expr).to_string(), keys)
    }

    #[test]
    fn captures_simple_id_call() {
        let (out, ids) = rewrite(quote!(id("hero")));
        assert_eq!(ids, vec!["hero".to_string()]);
        assert!(out.contains("__id_lookup_0"));
    }

    #[test]
    fn leaves_other_calls_alone() {
        let (out, ids) = rewrite(quote!(other("hero")));
        assert!(ids.is_empty());
        assert!(out.contains("other"));
    }

    #[test]
    fn captures_bare_ident_arg() {
        let (out, ids) = rewrite(quote!(id(submit)));
        assert_eq!(ids, vec!["submit".to_string()]);
        assert!(out.contains("__id_lookup_0"));
    }

    #[test]
    fn skips_non_string_non_ident_arg() {
        let (_, ids) = rewrite(quote!(id(42)));
        assert!(ids.is_empty());
    }

    #[test]
    fn captures_nested_id_inside_struct_literal() {
        let (out, ids) = rewrite(quote!(MirrorOf {
            target: id("src"),
            fade: 128
        }));
        assert_eq!(ids, vec!["src".to_string()]);
        assert!(out.contains("__id_lookup_0"));
        assert!(out.contains("fade"));
    }

    #[test]
    fn captures_multiple_ids_in_same_expr() {
        let (out, ids) = rewrite(quote!(Pair {
            a: id("x"),
            b: id("y")
        }));
        assert_eq!(ids, vec!["x".to_string(), "y".to_string()]);
        assert!(out.contains("__id_lookup_0"));
        assert!(out.contains("__id_lookup_1"));
    }
}
