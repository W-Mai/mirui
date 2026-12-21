use super::*;
use quote::quote;
use syn::parse_quote;

#[test]
fn checks_requirement_declarations_at_the_type() {
    let parse =
        |tokens| options(tokens, &parse_quote!(Test), &parse_quote!(<T>)).map(|o| o.required);
    for invalid in [
        quote!(requires()),
        quote!(requires(Self)),
        quote!(requires(Test<T>)),
        quote!(requires(A, A)),
        quote!(requires(A), requires(B)),
        quote!(requires = A),
        quote!(other(A)),
    ] {
        assert!(parse(invalid).is_err());
    }
    assert!(parse(quote!()).unwrap().is_empty());
    assert_eq!(
        parse(quote!(requires(another::Test, State<T>),))
            .unwrap()
            .len(),
        2
    );
}
