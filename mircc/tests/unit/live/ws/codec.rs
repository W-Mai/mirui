use super::*;

#[test]
fn frame_codec_roundtrips_small_and_extended_masked_payloads() {
    for &len in &[0usize, 1, 125, 126, 1024] {
        let payload: Vec<u8> = (0..len)
            .map(|i| (i.wrapping_mul(37) & 0xFF) as u8)
            .collect();
        for masked in [false, true] {
            let wire = encode_frame(0x1, &payload, masked);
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
