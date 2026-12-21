use super::*;

fn kept(source: &str) -> String {
    let mut file = syn::parse_file(source).expect("parses");
    strip(&mut file);
    let names: Vec<String> = file
        .items
        .iter()
        .map(|item| match item {
            Item::Fn(f) => f.sig.ident.to_string(),
            Item::Mod(m) => m.ident.to_string(),
            Item::Impl(i) => format!("impl[{}]", i.items.len()),
            _ => "?".into(),
        })
        .collect();
    names.join(" ")
}

#[test]
fn test_only_items_are_removed() {
    assert_eq!(
        kept(
            "fn a() {}
             #[cfg(test)] mod tests {}
             #[cfg(not(test))] fn b() {}
             #[cfg(all(test, feature = \"x\"))] fn c() {}
             #[cfg(any(test, feature = \"x\"))] fn d() {}
             #[cfg(feature = \"x\")] fn e() {}
             impl S { #[cfg(test)] fn t() {} fn u() {} }"
        ),
        "a b d e impl[1]"
    );
}

#[test]
fn nested_and_block_items_are_removed() {
    let mut file =
        syn::parse_file("mod m { #[cfg(test)] fn t() {} fn u() { #[cfg(test)] fn v() {} } }")
            .expect("parses");
    strip(&mut file);
    let text = quote::quote!(#file).to_string();
    assert!(!text.contains("fn t") && !text.contains("fn v"), "{text}");
    assert!(text.contains("fn u"), "{text}");
}

#[test]
fn inner_file_attr_statements_fields_variants_and_arms_are_removed() {
    let mut whole = syn::parse_file("#![cfg(test)]\nfn only_in_tests() {}").expect("parses");
    strip(&mut whole);
    assert!(whole.items.is_empty());

    let mut file = syn::parse_file(
        "struct S { a: i32, #[cfg(test)] b: App }
         enum E { A, #[cfg(test)] B(World) }
         fn f(e: E) -> i32 {
             #[cfg(test)]
             assert_eq!(1, 2);
             #[cfg(test)]
             { host_only(); }
             match e {
                 E::A => 1,
                 #[cfg(test)]
                 E::B(_) => 2,
             }
         }",
    )
    .expect("parses");
    strip(&mut file);
    let text = quote::quote!(#file).to_string();
    assert!(!text.contains("App"), "{text}");
    assert!(!text.contains("World"), "{text}");
    assert!(!text.contains("assert_eq"), "{text}");
    assert!(!text.contains("host_only"), "{text}");
    assert!(!text.contains("E :: B"), "{text}");
    assert!(text.contains("E :: A => 1"), "{text}");
}
