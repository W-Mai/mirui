use super::*;

#[test]
fn accepts_bare_export_in_either_position() {
    assert!(syn::parse_str::<SystemArgs>("export, order = Animation").is_ok());
    assert!(syn::parse_str::<SystemArgs>("order = Animation, export").is_ok());
    assert!(syn::parse_str::<SystemArgs>("order = Animation, export, export").is_err());
}
