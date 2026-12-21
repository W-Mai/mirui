use super::*;

#[test]
fn hex_round_trip_covers_byte_range() {
    let bytes: Vec<u8> = (0..=255u8).collect();
    let encoded = hex_encode(&bytes);
    let decoded = hex_decode(&encoded).expect("decode");
    assert_eq!(decoded, bytes);
}

#[test]
fn hex_round_trip_empty() {
    assert_eq!(hex_encode(&[]), "");
    assert_eq!(hex_decode("").expect("decode"), Vec::<u8>::new());
}

#[test]
fn hex_decode_rejects_odd_length() {
    assert!(hex_decode("abc").is_none());
}

#[test]
fn hex_decode_rejects_non_hex_char() {
    assert!(hex_decode("zz").is_none());
}

#[test]
fn hex_decode_accepts_uppercase() {
    assert_eq!(
        hex_decode("DEADBEEF").unwrap(),
        vec![0xDE, 0xAD, 0xBE, 0xEF]
    );
}
