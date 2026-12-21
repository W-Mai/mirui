use super::*;
use quote::ToTokens;

#[test]
fn relative_types_and_constants_keep_their_authored_scope() {
    let ty: Type = syn::parse_quote! {
        (
            [self::Value; super::WIDTH],
            <self::Node as super::Project<crate::Value>>::Output,
            [u8; <self::Node as super::Project<crate::Value>>::WIDTH],
            ::core::option::Option<Imported>,
        )
    };
    let expected: Type = syn::parse_quote! {
        (
            [super::Value; super::super::WIDTH],
            <super::Node as super::super::Project<crate::Value>>::Output,
            [u8; <super::Node as super::super::Project<crate::Value>>::WIDTH],
            ::core::option::Option<Imported>,
        )
    };
    assert_eq!(
        ChildScope::ty(&ty).into_token_stream().to_string(),
        expected.into_token_stream().to_string(),
    );
    assert!(ty.into_token_stream().to_string().contains("self :: Node"));
}

#[test]
fn expressions_paths_and_generic_bounds_move_without_mutating_the_original() {
    let expression: Expr =
        syn::parse_quote!(<self::Node as super::Project>::WIDTH + super::super::WIDTH);
    let expected: Expr = syn::parse_quote!(
        <super::Node as super::super::Project>::WIDTH + super::super::super::WIDTH
    );
    assert_eq!(
        ChildScope::expression(&expression)
            .into_token_stream()
            .to_string(),
        expected.into_token_stream().to_string(),
    );

    let path: Expr = syn::parse_quote!(self::install::callback());
    let expected_path: Expr = syn::parse_quote!(super::install::callback());
    assert_eq!(
        ChildScope::expression(&path)
            .into_token_stream()
            .to_string(),
        expected_path.into_token_stream().to_string(),
    );

    let mut generics: Generics = syn::parse_quote!(<T: super::Project<self::Node>>);
    generics.where_clause = Some(syn::parse_quote!(where self::Node: super::Project));
    let mut expected: Generics = syn::parse_quote!(<T: super::super::Project<super::Node>>);
    expected.where_clause = Some(syn::parse_quote!(where super::Node: super::super::Project));
    let rebased = ChildScope::generics(&generics);
    assert_eq!(
        rebased.params.into_token_stream().to_string(),
        expected.params.into_token_stream().to_string(),
    );
    assert_eq!(
        rebased.where_clause.into_token_stream().to_string(),
        expected.where_clause.into_token_stream().to_string(),
    );
    assert!(
        generics
            .params
            .into_token_stream()
            .to_string()
            .contains("self :: Node")
    );
}
