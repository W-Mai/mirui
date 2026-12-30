use mirui_live::wire::crc32c;
use mirui_test_support::temp::TempDir;

use super::*;

#[test]
fn parse_typed_wire_val_handles_explicit_and_inferred_scalars() {
    assert_eq!(
        parse_typed_wire_val("bool", "true"),
        mirui_live::wire::WireVal::Bool(true)
    );
    assert_eq!(
        parse_typed_wire_val("u8", "42"),
        mirui_live::wire::WireVal::I32(42)
    );
    assert_eq!(
        parse_typed_wire_val("fixed", "1.5"),
        mirui_live::wire::WireVal::FixedBits(384)
    );
    assert_eq!(
        parse_typed_wire_val("str", "123"),
        mirui_live::wire::WireVal::Str("123")
    );
    assert_eq!(
        parse_typed_wire_val("", "false"),
        mirui_live::wire::WireVal::Bool(false)
    );
    assert_eq!(
        parse_typed_wire_val("", "99"),
        mirui_live::wire::WireVal::I32(99)
    );
}

#[test]
fn base_cache_roundtrips_rejects_corruption_and_keeps_latest_under_eviction() {
    let tmp = TempDir::new("mircc-live-base-cache");
    let root = tmp.path();

    // Store 6 distinct bundles rapidly (exceeding MAX_CACHED_BASE_BUNDLES = 4);
    // the freshly stored latest bundle must never be evicted on mtime ties.
    let mut last_bytes = Vec::new();
    for i in 0..6u8 {
        let payload = vec![i.wrapping_add(1); 64 + usize::from(i)];
        store_cached_base(root, &payload);
        let loaded = load_cached_base(root, payload.len() as u32, crc32c(&payload))
            .expect("freshly stored bundle must remain readable");
        assert_eq!(loaded, payload);
        last_bytes = payload;
    }

    let entries: Vec<_> = std::fs::read_dir(root.join("base"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("mirx"))
        .collect();
    assert!(entries.len() <= MAX_CACHED_BASE_BUNDLES);

    // Corrupt file contents (same length, bad CRC) must return None.
    let len = last_bytes.len() as u32;
    let digest = crc32c(&last_bytes);
    let path = base_cache_path(root, len, digest);
    let mut bad = last_bytes.clone();
    bad[0] ^= 0xFF;
    std::fs::write(&path, &bad).unwrap();
    assert!(load_cached_base(root, len, digest).is_none());

    // Wrong file size must also be rejected before allocating/reading.
    std::fs::write(&path, [0u8; 4]).unwrap();
    assert!(load_cached_base(root, len, digest).is_none());
}
