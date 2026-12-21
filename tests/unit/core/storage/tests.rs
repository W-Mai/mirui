use super::*;

#[test]
fn memory_storage_round_trip() {
    let mut s = MemoryStorage::new();
    assert_eq!(s.read("foo"), Ok(None));
    assert_eq!(s.write("foo", b"bar"), Ok(WriteOutcome::Written));
    let allocations = crate::test_support::tracked_allocations(|| {
        assert_eq!(s.write("foo", b"bar"), Ok(WriteOutcome::Unchanged));
    });
    assert_eq!(allocations, 0);
    assert_eq!(s.read("foo").unwrap().as_deref(), Some(b"bar".as_slice()));
    s.remove("foo").unwrap();
    assert_eq!(s.read("foo"), Ok(None));
}

#[test]
fn kv_codec_round_trip() {
    let mut map = BTreeMap::new();
    map.insert(String::from("alpha"), Vec::from(b"hello".as_slice()));
    map.insert(String::from("β"), Vec::from(b"\x00\x01\x02".as_slice()));
    let bytes = encode_kv(&map).unwrap();
    let back = decode_kv(&bytes).expect("decode");
    assert_eq!(back, map);
}

#[test]
fn kv_codec_empty() {
    let map = BTreeMap::new();
    let bytes = encode_kv(&map).unwrap();
    assert_eq!(decode_kv(&bytes).expect("decode"), map);
}

#[test]
fn kv_codec_rejects_truncated_input() {
    let mut map = BTreeMap::new();
    map.insert(String::from("k"), Vec::from(b"v".as_slice()));
    let mut bytes = encode_kv(&map).unwrap();
    bytes.truncate(bytes.len() - 1);
    assert!(decode_kv(&bytes).is_none());
}

#[test]
fn kv_codec_rejects_ambiguous_records_and_unrepresentable_lengths() {
    let mut map = BTreeMap::new();
    map.insert(String::from("k"), vec![1]);
    let mut bytes = encode_kv(&map).unwrap();
    let record = bytes[4..].to_vec();
    bytes[..4].copy_from_slice(&2_u32.to_le_bytes());
    bytes.extend_from_slice(&record);
    assert!(decode_kv(&bytes).is_none());
    let mut bytes = encode_kv(&map).unwrap();
    bytes.push(0);
    assert!(decode_kv(&bytes).is_none());
    map.insert("x".repeat(u16::MAX as usize + 1), vec![]);
    assert_eq!(encode_kv(&map), Err(StorageError::Capacity));
}

#[test]
fn shared_storage_clones_share_one_backend() {
    let mut a = MemoryStorage::new().into_shared();
    let mut b = a.clone();
    assert_eq!(a.write("profile", b"v1"), Ok(WriteOutcome::Written));
    assert_eq!(
        b.read("profile").unwrap().as_deref(),
        Some(b"v1".as_slice())
    );
    assert_eq!(b.write("run", b"chk"), Ok(WriteOutcome::Written));
    assert_eq!(a.read("run").unwrap().as_deref(), Some(b"chk".as_slice()));
    assert_eq!(a.write("run", b"chk"), Ok(WriteOutcome::Unchanged));
    b.remove("profile").unwrap();
    assert_eq!(a.read("profile"), Ok(None));
}

#[test]
fn shared_storage_uses_single_rc_allocation_without_double_boxing() {
    let mem = MemoryStorage::new();
    let mut shared = None;
    let allocs = crate::test_support::tracked_allocations(|| {
        shared = Some(SharedStorage::new(mem));
    });
    // One Rc<RefCell<dyn Storage>> allocation, no extra Box<dyn Storage>.
    assert_eq!(allocs, 1);
    drop(shared);
}
