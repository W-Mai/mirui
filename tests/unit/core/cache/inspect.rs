use super::*;
use crate::core::cache::{HashLookup, Lru, MaxSize as M};
use alloc::vec::Vec;

#[test]
fn registry_refresh_reuses_storage_and_tracks_cache_membership() {
    let mut first: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(M::Count(2)).name("first").build();
    let second: Cache<u32, u32, Lru, HashLookup<u32>> = Cache::builder()
        .max_size(M::Count(4))
        .name("second")
        .build();
    let mut registry = CacheRegistry::default();
    registry.refresh(
        [&first, &second]
            .into_iter()
            .map(|c| CacheStatsSnapshot::capture(c)),
    );
    first.entry(1).or_insert_with(|| 10);
    let allocations = crate::test_support::tracked_allocations(|| {
        registry.refresh(
            [&second, &first]
                .into_iter()
                .map(|c| CacheStatsSnapshot::capture(c)),
        );
    });
    assert_eq!(allocations, 0);
    assert_eq!(registry.snapshots()[0].name, "second");
    assert_eq!(registry.snapshots()[0].max_size, M::Count(4));
    assert_eq!(registry.snapshots()[1].name, "first");
    assert_eq!(registry.snapshots()[1].len, 1);
    assert_eq!(registry.snapshots()[1].stats.insert_count, 1);
    registry.refresh(core::iter::once(CacheStatsSnapshot::capture(&first)));
    assert_eq!(registry.snapshots().len(), 1);
    assert_eq!(registry.snapshots()[0].name, "first");
    registry.refresh(core::iter::empty());
    assert!(registry.snapshots().is_empty());
    assert_eq!(registry.snapshots.capacity(), 0);
    registry.refresh(core::iter::once(CacheStatsSnapshot::capture(&second)));
    assert_eq!(registry.snapshots().len(), 1);
    assert_eq!(registry.snapshots()[0].name, "second");
}

#[test]
fn cache_inspect_reports_name_stats_len_max() {
    let mut cache: Cache<u32, u32, Lru, HashLookup<u32>> = Cache::builder()
        .max_size(M::Count(8))
        .name("test_cache")
        .build();
    cache.entry(1).or_insert_with(|| 10);

    let view: &dyn CacheInspect = &cache;
    assert_eq!(view.cache_name(), "test_cache");
    assert_eq!(view.cache_len(), 1);
    assert_eq!(*view.cache_max_size(), M::Count(8));
    assert_eq!(view.cache_stats().insert_count, 1);
}

#[test]
fn unnamed_cache_falls_back() {
    let cache: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(M::Count(2)).build();
    let view: &dyn CacheInspect = &cache;
    assert_eq!(view.cache_name(), "<unnamed>");
}

#[test]
fn inspect_caches_walks_a_collection() {
    struct Two<A, B>(A, B);
    impl<A: CacheInspect, B: CacheInspect> InspectCaches for Two<A, B> {
        fn inspect_caches(&self) -> impl Iterator<Item = (&'static str, &dyn CacheInspect)> + '_ {
            [("first", &self.0 as &dyn CacheInspect), ("second", &self.1)].into_iter()
        }
    }

    let c1: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(M::Count(2)).name("c1").build();
    let c2: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(M::Count(4)).name("c2").build();
    let two = Two(c1, c2);

    let names: Vec<_> = two.inspect_caches().map(|(n, _)| n).collect();
    assert_eq!(names, ["first", "second"]);
}
