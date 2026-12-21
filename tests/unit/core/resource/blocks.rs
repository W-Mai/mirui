use super::*;

#[test]
fn payload_budget_counts_pending_and_pinned_evictions_without_hot_allocation() {
    let mut pool = BlockPool::new(8, MaxSize::Bytes(16), 2).unwrap();
    let source = pool.new_source().unwrap();
    let allocations = crate::test_support::tracked_allocations(|| {
        let (a, mut bytes) = pool.begin(BlockKey { source, offset: 0 }).unwrap();
        let address = bytes.as_slice().as_ptr();
        bytes.as_mut_slice().copy_from_slice(b"abcdefgh");
        let old = pool.finish(a, bytes, Ok((8, false))).unwrap();
        let (b, bytes) = pool.begin(BlockKey { source, offset: 8 }).unwrap();
        assert!(matches!(
            pool.begin(BlockKey { source, offset: 16 }),
            Err(AssetError::Capacity)
        ));
        assert_eq!(old.bytes(), b"abcdefgh");
        assert_eq!(old.bytes().as_ptr(), address);
        let second = pool.finish(b, bytes, Ok((8, true))).unwrap();
        assert!(second.eof());
        drop(old);
        let (c, bytes) = pool.begin(BlockKey { source, offset: 16 }).unwrap();
        assert_eq!(bytes.as_slice().as_ptr(), address);
        assert!(
            pool.finish(c, bytes, Err(AssetError::Io("read failed")))
                .is_err()
        );
        assert_eq!(second.key().offset, 8);
    });
    assert_eq!(allocations, 0);
}

#[test]
fn opened_identity_and_disabled_cache_preserve_boundaries() {
    let mut pool = BlockPool::new(4, MaxSize::Count(2), 1).unwrap();
    let a = pool.new_source().unwrap();
    let b = pool.new_source().unwrap();
    let (write, bytes) = pool
        .begin(BlockKey {
            source: a,
            offset: 4,
        })
        .unwrap();
    let lease = pool.finish(write, bytes, Ok((3, true))).unwrap();
    assert_eq!(pool.acquire(a, 5).unwrap().bytes().len(), 3);
    assert!(pool.acquire(a, 7).unwrap().eof());
    assert!(pool.acquire(a, 8).is_none());
    assert!(pool.acquire(b, 5).is_none());
    drop(lease);
    let mut pool = BlockPool::new(4, MaxSize::Disabled, 1).unwrap();
    assert_eq!(pool.block_size(), 4);
    let (write, bytes) = pool
        .begin(BlockKey {
            source: a,
            offset: 0,
        })
        .unwrap();
    let lease = pool.finish(write, bytes, Ok((4, false))).unwrap();
    assert!(pool.acquire(a, 0).is_none());
    assert!(
        pool.begin(BlockKey {
            source: a,
            offset: 4
        })
        .is_err()
    );
    drop(lease);
    assert!(
        pool.begin(BlockKey {
            source: a,
            offset: 4
        })
        .is_ok()
    );
}
