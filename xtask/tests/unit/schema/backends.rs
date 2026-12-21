use super::branches_in;

fn count(source: &str) -> usize {
    branches_in(&syn::parse_str(source).unwrap(), true).len()
}

#[test]
fn name_branches_are_reported() {
    for source in [
        r#"fn f(name: &str) -> bool { name == "Scroll" }"#,
        r#"fn f(fields: &Set) -> bool { fields.contains("clip_children") }"#,
        r#"fn f(name: &str) -> bool { matches!(name, "left") }"#,
        r#"fn f(name: &str) { match name { "border_color" => {} _ => {} } }"#,
        r#"fn f(id: Option<WidgetId>) -> bool { id == Some(WidgetId::Slider) }"#,
        r#"fn f(id: Option<WidgetId>) -> bool { matches!(id, Some(WidgetId::Slider)) }"#,
        r#"fn f() { for field in ["top"] { read(field); } }"#,
    ] {
        assert_eq!(count(source), 1, "{source}");
    }
}

#[test]
fn variant_dispatch_and_other_strings_pass() {
    for source in [
        r#"fn f(id: WidgetId) { match id { WidgetId::Slider => slider(), _ => {} } }"#,
        r#"fn f(name: &str) -> bool { name == "animate" }"#,
        r#"fn f() { error("`left` needs a value"); }"#,
    ] {
        assert_eq!(count(source), 0, "{source}");
    }
}
