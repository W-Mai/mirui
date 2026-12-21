use super::*;

fn parse_meta(source: &str) -> syn::Result<ProgramMeta> {
    let file: syn::File = syn::parse_str(source)?;
    let mut meta = ProgramMeta::default();
    for item in &file.items {
        meta.absorb_item("", item)?;
    }
    Ok(meta)
}

#[test]
fn parses_unit_tuple_and_named_components() {
    let meta = parse_meta("#[component] struct Tag; #[mirui::component] struct Speed(Fixed); #[component] struct Spin { speed: Fixed, active: Option<bool> }").unwrap();
    assert!(matches!(meta.components[0].1.fields, syn::Fields::Unit));
    assert!(matches!(
        meta.components[1].1.fields,
        syn::Fields::Unnamed(_)
    ));
    assert!(matches!(meta.components[2].1.fields, syn::Fields::Named(_)));
    assert!(meta.plain_structs.is_empty());
}

#[test]
fn parses_typed_component_fields_and_rejects_bad_attrs() {
    for field in [
        "data: Vec<i32>",
        "data: Option<Option<bool>>",
        "data: f32",
        "theme: ThemeId",
    ] {
        let source = format!("#[component] struct OkComp {{ {field} }}");
        let meta = parse_meta(&source).expect("typed component field parses");
        assert_eq!(meta.components.len(), 1);
    }
    let bad = "#[component] struct Bad { #[animate(Speed)] data: i32 }";
    let error = parse_meta(bad).err().expect("rejected attr");
    assert!(
        error
            .to_string()
            .contains("not a component field attribute"),
        "{error}"
    );
}
