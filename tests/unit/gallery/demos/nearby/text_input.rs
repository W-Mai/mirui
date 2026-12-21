use super::*;
#[test]
fn wifi_compact_edits_resolve_every_printable_ascii_byte_without_owned_payloads() {
    assert_eq!(core::mem::size_of::<Edit>(), 2);
    for byte in b' '..=b'~' {
        assert_eq!(Edit::text(byte).as_bytes(), &[byte]);
    }
}
