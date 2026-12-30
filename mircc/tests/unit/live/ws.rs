use super::*;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn sha1_matches_rfc3174_vectors() {
    assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    assert_eq!(
        hex(&sha1(b"abc")),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
    assert_eq!(
        hex(&sha1(
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
        )),
        "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
    );
}

#[test]
fn base64_matches_rfc4648_vectors_and_rejects_malformed() {
    let cases = [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
    ];
    for (plain, encoded) in cases {
        assert_eq!(base64_encode(plain.as_bytes()), encoded);
        assert_eq!(base64_decode(encoded).unwrap(), plain.as_bytes());
    }
    assert!(base64_decode("abc").is_err());
    assert!(base64_decode("Zg==Zg==").is_err());
    assert!(base64_decode("@@@@").is_err());
}

#[test]
fn ws_accept_key_matches_rfc6455_vector() {
    assert_eq!(
        ws_accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
}

#[test]
fn frame_codec_roundtrips_small_and_extended_masked_payloads() {
    for &len in &[0usize, 1, 125, 126, 1024] {
        let payload: Vec<u8> = (0..len)
            .map(|i| (i.wrapping_mul(37) & 0xFF) as u8)
            .collect();
        for masked in [false, true] {
            let wire = encode_frame(0x1, &payload, masked);
            // Any strict prefix must return Ok(None) without erroring.
            if wire.len() > 1 {
                assert!(try_decode_frame(&wire[..wire.len() - 1]).unwrap().is_none());
            }
            let decoded = try_decode_frame(&wire).unwrap().expect("complete frame");
            assert!(decoded.fin);
            assert_eq!(decoded.opcode, 0x1);
            assert_eq!(decoded.consumed, wire.len());
            assert_eq!(decoded.payload, payload);
        }
    }
}

#[test]
fn parse_ws_url_validates_scheme_host_and_ipv6() {
    assert_eq!(
        parse_ws_url("ws://127.0.0.1:4174").unwrap(),
        (
            "127.0.0.1".into(),
            4174,
            "/".into(),
            "127.0.0.1:4174".into()
        )
    );
    assert_eq!(
        parse_ws_url("ws://[::1]:4174/live").unwrap(),
        ("::1".into(), 4174, "/live".into(), "[::1]:4174".into())
    );
    assert!(parse_ws_url("http://127.0.0.1:4174").is_err());
    assert!(parse_ws_url("ws://127.0.0.1:notaport").is_err());
}
