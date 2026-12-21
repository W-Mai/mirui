use super::*;

#[test]
fn text_round_trips_without_lossy_surrogates_or_newline_rewriting() {
    for text in ["", "hello", "你好 🦀", "a\nb\r\nc\r", "\u{feff}abc"] {
        let native = encode(text.as_bytes()).unwrap();
        assert_eq!(&native[native.len() - 2..], &[0, 0]);
        assert_eq!(decode(&native).unwrap(), text.as_bytes());
    }
    assert!(encode(b"a\0b").is_err());
    assert!(encode(&[0xff]).is_err());
}

#[test]
fn only_aligned_terminators_bound_native_text() {
    assert_eq!(decode(&[0, 1, 0, 0]).unwrap(), "Ā".as_bytes());
    let mut native = encode("🦀".as_bytes()).unwrap();
    native.extend_from_slice(&[0xff, 0xd8, 0xff]);
    assert_eq!(decode(&native).unwrap(), "🦀".as_bytes());
    assert!(decode(&[0x61, 0, 0]).is_err());
    assert!(decode(&[0, 0xd8, 0, 0]).is_err());
    assert!(decode(&[0, 0xdc, 0, 0]).is_err());
    assert!(decode(&[0, 0xd8, 0x61, 0, 0, 0]).is_err());
    assert!(decode(&[]).is_err());
}
