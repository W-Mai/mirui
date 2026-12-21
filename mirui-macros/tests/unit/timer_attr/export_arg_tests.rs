use super::*;

#[test]
fn accepts_bare_export_in_either_position() {
    assert!(syn::parse_str::<TimerArgs>("export, every = 50").is_ok());
    assert!(syn::parse_str::<TimerArgs>("every = 50, export").is_ok());
    assert!(syn::parse_str::<TimerArgs>("every = 50, export, export").is_err());
}
