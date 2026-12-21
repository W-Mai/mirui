use super::*;
use proc_macro2::TokenStream;
use quote::quote;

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
fn captures_simple_and_nested_id_calls() {
    let (out, ids) = rewrite(quote!(Pair {
        a: id("x"),
        b: id(y)
    }));
    assert_eq!(ids, vec!["x".to_string(), "y".to_string()]);
    assert!(out.contains("__id_lookup_0"));
    assert!(out.contains("__id_lookup_1"));
}
