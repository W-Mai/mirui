use super::{copies_in, declared_enums};

#[test]
fn wire_enum_declarations_are_found_at_any_depth() {
    let source = r#"
        crate::wire::wire_enum!(#[doc = "d"] Foo { A, B });
        macro_rules! declare { () => { token_enum!(Bar { A => "a" }); }; }
        macro_rules! forward { ($name:ident) => { wire_enum!($name { A }); }; }
    "#;
    let mut names = std::collections::BTreeMap::new();
    declared_enums(source.parse().unwrap(), &mut names);
    assert_eq!(
        names.into_iter().collect::<Vec<_>>(),
        [("Bar".to_owned(), true), ("Foo".to_owned(), false)]
    );
}

fn findings(source: &str) -> usize {
    copies_in("consumer.rs", &syn::parse_str(source).unwrap()).len()
}

#[test]
fn restated_tables_are_reported() {
    for copy in [
        r#"enum SystemSlot { SimInput, DeltaTime, InteractionState, Animation, Timer,
            ScrollInertia, LazyList, TabPages, Normal, PreRender }"#,
        r#"fn f(name: &str) -> u32 { match name { "Row" => 0, "Column" => 1, _ => 2 } }"#,
        r#"fn f(name: &str) -> bool { matches!(name, "ICON_HOME" | "ICON_CHECK") }"#,
        r#"fn f(raw: u8) -> FlexDirection {
            match raw { 0 => FlexDirection::Row, _ => FlexDirection::Column,
                1 => FlexDirection::Stack } }"#,
        r#"fn f(r: ScrollEndReason) -> u32 {
            match r { ScrollEndReason::Settled => 0, ScrollEndReason::Cancelled => 1 } }"#,
        r#"fn f() { decode(&[TouchAction::Auto, TouchAction::None]); }"#,
        r#"const EASES: [&str; 2] = ["out_quad", "in_cubic"];"#,
        r#"fn f(name: &str) -> Option<&str> { match name {
            "LINEAR" => Some("linear"), "OUT_QUAD" => Some("out_quad"), _ => None } }"#,
        r#"fn f(name: &str) -> u32 { match name {
            "Axis::Both" | "Row" | "Column" | "Stack" | "x" | "y" | "z" => 0, _ => 1 } }"#,
        r#"fn f(s: AnimTransitionSpec) -> String {
            format!("{},{}", s.kind_or_ease, s.param_raw) }"#,
        r#"fn f(fields: &mut Split) -> Option<AnimTransitionSpec> {
            Some(AnimTransitionSpec { duration_ms: fields.next()?.parse().ok()?, ..BASE }) }"#,
    ] {
        assert_eq!(findings(copy), 1, "{copy}");
    }
}

#[test]
fn single_variants_and_unrelated_spellings_pass() {
    for source in [
        r#"fn f(name: &str) -> bool { matches!(name, "Some" | "None") }"#,
        r#"fn f(name: &str) -> u8 { match name { "width" => 0, "height" => 1, _ => 2 } }"#,
        r#"fn f(key: SystemSlot) -> bool { key == SystemSlot::Normal }"#,
    ] {
        assert_eq!(findings(source), 0, "{source}");
    }
}
