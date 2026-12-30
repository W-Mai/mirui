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
fn frame_codec_rejects_rsv_bits_and_invalid_control_frames() {
    // Non-zero RSV1 bit on a text frame must fail.
    assert!(try_decode_frame(&[0xC1, 0x00]).is_err());
    // Fragmented Ping (FIN=0, opcode=0x9) must fail.
    assert!(try_decode_frame(&[0x09, 0x00]).is_err());
    // Control frame with 126-byte payload must fail.
    let mut big_ping = vec![0x89, 126, 0x00, 126];
    big_ping.extend_from_slice(&[0u8; 126]);
    assert!(try_decode_frame(&big_ping).is_err());
}

#[test]
fn parse_ws_url_validates_scheme_host_query_and_ipv6() {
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
        parse_ws_url("ws://127.0.0.1:4174?client=cli").unwrap(),
        (
            "127.0.0.1".into(),
            4174,
            "/?client=cli".into(),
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
