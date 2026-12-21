use super::*;

#[test]
fn accepts_bare_export_in_either_position() {
    assert!(syn::parse_str::<AnimateArgs>("export, component = Comp").is_ok());
    assert!(syn::parse_str::<AnimateArgs>("component = Comp, export").is_ok());
    assert!(syn::parse_str::<AnimateArgs>("component = Comp, export, export").is_err());
}
