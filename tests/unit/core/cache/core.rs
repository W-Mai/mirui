use super::*;
use crate::core::cache::NoEvict;

#[test]
fn count_mode_evicts_lru_on_capacity_overflow() {
    let mut cache: Cache<u32, alloc::string::String, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Count(2)).build();

    let h1 = cache.entry(1).or_insert_with(|| "a".into());
    let _h2 = cache.entry(2).or_insert_with(|| "b".into());
    let _h1_again = cache.acquire(&1).unwrap();
    let _h3 = cache.entry(3).or_insert_with(|| "c".into());
    assert!(cache.acquire(&1).is_some());
    assert!(cache.acquire(&3).is_some());
    assert!(cache.acquire(&2).is_none());
    assert_eq!(&*h1, "a");
}

#[test]
fn entry_or_insert_with_returns_existing_handle_on_hit() {
    let mut cache: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Count(8)).build();
    let h1 = cache.entry(1).or_insert_with(|| 100);
    let h2 = cache.entry(1).or_insert_with(|| {
        panic!("factory must not run on hit");
    });
    assert_eq!(*h1, 100);
    assert_eq!(*h2, 100);
    assert_eq!(cache.stats().hit_count, 1);
    assert_eq!(cache.stats().miss_count, 1);
}

#[test]
fn drop_marks_invalid_and_keeps_outside_handles_alive() {
    let mut cache: Cache<u32, alloc::string::String, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Count(4)).build();
    let h = cache.entry(1).or_insert_with(|| "x".into());
    assert!(!h.is_invalid());
    cache.drop(&1);
    assert!(h.is_invalid());
    assert_eq!(&*h, "x");
    assert!(cache.acquire(&1).is_none());
}

#[test]
fn on_evict_callback_fires_only_on_algorithmic_eviction() {
    use core::cell::RefCell;
    let log = crate::core::threading::Shared::new(critical_section::Mutex::new(RefCell::new(
        alloc::vec::Vec::new(),
    )));
    let log_for_cb = log.clone();
    let mut cache: Cache<u32, alloc::string::String, Lru, HashLookup<u32>> = Cache::builder()
        .max_size(MaxSize::Count(2))
        .on_evict(move |k: &u32, v: &alloc::string::String| {
            critical_section::with(|cs| {
                log_for_cb
                    .as_ref()
                    .borrow(cs)
                    .borrow_mut()
                    .push((*k, v.clone()));
            });
        })
        .build();
    cache.entry(1).or_insert_with(|| "a".into());
    cache.entry(2).or_insert_with(|| "b".into());
    cache.drop(&1);
    critical_section::with(|cs| assert!(log.as_ref().borrow(cs).borrow().is_empty()));
    cache.clear();
    critical_section::with(|cs| assert!(log.as_ref().borrow(cs).borrow().is_empty()));
    cache.entry(10).or_insert_with(|| "x".into());
    cache.entry(11).or_insert_with(|| "y".into());
    cache.entry(12).or_insert_with(|| "z".into());
    critical_section::with(|cs| {
        let entries = log.as_ref().borrow(cs).borrow();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0], (10, "x".into()));
    });
}

#[test]
fn drop_and_evict_count_separately() {
    let mut cache: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Count(2)).build();
    cache.entry(1).or_insert_with(|| 1);
    cache.entry(2).or_insert_with(|| 2);
    cache.drop(&1);
    assert_eq!(cache.stats().drop_count, 1);
    assert_eq!(cache.stats().evict_count, 0);

    cache.entry(3).or_insert_with(|| 3);
    cache.entry(4).or_insert_with(|| 4); // evicts 2
    assert_eq!(cache.stats().drop_count, 1);
    assert_eq!(cache.stats().evict_count, 1);
}

#[test]
fn acquire_miss_increments_miss_count() {
    let mut cache: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Count(2)).build();
    cache.entry(1).or_insert_with(|| 100);
    let _ = cache.acquire(&1); // hit
    let _ = cache.acquire(&999); // miss
    assert_eq!(cache.stats().hit_count, 1);
    assert_eq!(cache.stats().miss_count, 2); // entry()@1 + acquire(999)
}

#[test]
fn disabled_cache_returns_detached_invalid_handle() {
    let mut cache: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Disabled).build();
    let h = cache.entry(1).or_insert_with(|| 42);
    assert_eq!(*h, 42);
    assert!(h.is_invalid(), "detached handle must be invalid");
    assert_eq!(cache.len(), 0);
    assert!(cache.acquire(&1).is_none());
}

#[test]
fn count_zero_cache_returns_detached_invalid_handle() {
    let mut cache: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Count(0)).build();
    let h = cache.entry(1).or_insert_with(|| 7);
    assert_eq!(*h, 7);
    assert!(h.is_invalid(), "detached handle must be invalid");
    assert_eq!(cache.len(), 0);
    assert!(cache.acquire(&1).is_none());
}

#[test]
fn unbound_never_evicts_and_keeps_all_handles_valid() {
    let mut cache: Cache<u32, u32, NoEvict, HashLookup<u32>> =
        CacheBuilder::default().max_size(MaxSize::Unbound).build();
    let mut handles = alloc::vec::Vec::new();
    for k in 0..1000u32 {
        handles.push(cache.entry(k).or_insert_with(|| k));
    }
    assert_eq!(cache.len(), 1000);
    assert_eq!(cache.stats().evict_count, 0);
    assert!(handles.iter().all(|h| !h.is_invalid()));
    assert_eq!(*cache.acquire(&0).unwrap(), 0);
    assert_eq!(*cache.acquire(&999).unwrap(), 999);
}

#[test]
#[should_panic(expected = "max_size must be configured")]
fn builder_panics_without_max_size() {
    let _: Cache<u32, u32, Lru, HashLookup<u32>> = Cache::builder().build();
}

#[test]
fn bytes_mode_evicts_lru_until_within_budget() {
    // budget = 24 bytes; each Vec<u32> entry is len*4 bytes.
    let mut cache: Cache<u32, alloc::vec::Vec<u32>, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Bytes(24)).build();

    // 3 × 8-byte entries fit (24 bytes total).
    cache.entry(1).or_insert_with(|| alloc::vec![10u32, 11]);
    cache.entry(2).or_insert_with(|| alloc::vec![20u32, 21]);
    cache.entry(3).or_insert_with(|| alloc::vec![30u32, 31]);
    assert_eq!(cache.current_size(), 24);
    assert_eq!(cache.len(), 3);

    // Touch 1 so 2 becomes the LRU victim.
    let _ = cache.acquire(&1);

    // 4th entry forces evict; 2 leaves first.
    cache.entry(4).or_insert_with(|| alloc::vec![40u32, 41]);
    assert!(cache.acquire(&2).is_none(), "lru victim must be evicted");
    assert!(cache.acquire(&1).is_some());
    assert!(cache.acquire(&3).is_some());
    assert!(cache.acquire(&4).is_some());
    assert_eq!(cache.current_size(), 24);
}

#[test]
fn bytes_mode_rejects_entry_larger_than_budget() {
    // 16-byte budget but inserting a 40-byte Vec<u32>.
    let mut cache: Cache<u32, alloc::vec::Vec<u32>, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Bytes(16)).build();
    let h = cache
        .entry(1)
        .or_insert_with(|| alloc::vec![1u32, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    assert!(h.is_invalid(), "oversized entry must come back detached");
    assert_eq!(cache.len(), 0);
    assert_eq!(cache.current_size(), 0);
}

#[test]
fn bytes_mode_zero_budget_rejects_everything() {
    let mut cache: Cache<u32, alloc::vec::Vec<u32>, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Bytes(0)).build();
    let h = cache.entry(1).or_insert_with(|| alloc::vec![1u32]);
    assert!(h.is_invalid());
    assert_eq!(cache.len(), 0);
}

#[test]
fn bytes_mode_current_size_decreases_on_drop() {
    let mut cache: Cache<u32, alloc::vec::Vec<u32>, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Bytes(64)).build();
    cache.entry(1).or_insert_with(|| alloc::vec![1u32, 2, 3]);
    cache.entry(2).or_insert_with(|| alloc::vec![4u32, 5]);
    assert_eq!(cache.current_size(), 20); // 12 + 8
    cache.drop(&1);
    assert_eq!(cache.current_size(), 8);
    cache.clear();
    assert_eq!(cache.current_size(), 0);
}

#[test]
fn slab_id_reuse_keeps_lru_consistent() {
    let mut cache: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Count(2)).build();
    for i in 0..10u32 {
        cache.entry(i).or_insert_with(|| i * 100);
    }
    assert!(cache.acquire(&8).is_some());
    assert!(cache.acquire(&9).is_some());
    assert!(cache.acquire(&7).is_none());
}

#[test]
fn cow_keyed_cache_queries_with_borrowed_str() {
    use alloc::borrow::Cow;
    let mut cache: Cache<Cow<'static, str>, u32, Lru, HashLookup<Cow<'static, str>>> =
        Cache::builder().max_size(MaxSize::Count(4)).build();
    cache.entry(Cow::Borrowed("alpha")).or_insert_with(|| 1);
    cache.entry(Cow::Owned("beta".into())).or_insert_with(|| 2);

    assert!(cache.acquire("alpha").is_some());
    assert_eq!(*cache.acquire("alpha").unwrap(), 1);
    assert!(cache.acquire("beta").is_some());
    assert_eq!(*cache.acquire("beta").unwrap(), 2);
    assert!(cache.acquire("missing").is_none());

    assert!(cache.drop("alpha"));
    assert!(cache.acquire("alpha").is_none());
    assert!(!cache.drop("missing"));
}

#[test]
fn cow_keyed_linear_cache_queries_with_borrowed_str() {
    use crate::core::cache::LinearLookup;
    use alloc::borrow::Cow;
    let mut cache: Cache<Cow<'static, str>, u32, Lru, LinearLookup<Cow<'static, str>>> =
        CacheBuilder::default().max_size(MaxSize::Count(4)).build();
    cache.entry(Cow::Borrowed("alpha")).or_insert_with(|| 1);
    cache.entry(Cow::Owned("beta".into())).or_insert_with(|| 2);

    assert_eq!(*cache.acquire("alpha").unwrap(), 1);
    assert_eq!(*cache.acquire("beta").unwrap(), 2);
    assert!(cache.acquire("missing").is_none());

    assert!(cache.drop("beta"));
    assert!(cache.acquire("beta").is_none());
}
