use super::*;
use crate::core::cache::{HashLookup, Lru, MaxSize};
use ::core::cell::Cell;

#[test]
fn no_ctx_ctor_runs_on_miss_only() {
    let calls = Cell::new(0u32);
    let cache: Cache<u32, alloc::string::String, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Count(8)).build();
    let mut wrapped = WithFactory::new(cache, |k: &u32| -> Result<alloc::string::String, ()> {
        calls.set(calls.get() + 1);
        Ok(alloc::format!("v{k}"))
    });

    let h1 = wrapped.entry(1).or_insert().unwrap();
    let h2 = wrapped.entry(1).or_insert().unwrap();
    assert_eq!(&*h1, "v1");
    assert_eq!(&*h2, "v1");
    assert_eq!(calls.get(), 1);
}

#[test]
fn no_ctx_ctor_error_propagates() {
    let cache: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Count(8)).build();
    let mut wrapped = WithFactory::new(cache, |_: &u32| -> Result<u32, &'static str> {
        Err("nope")
    });
    match wrapped.entry(1).or_insert() {
        Err(CacheError::Factory("nope")) => {}
        _ => panic!("expected Factory(\"nope\")"),
    }
    assert_eq!(wrapped.cache().len(), 0);
}

#[test]
fn into_inner_returns_cache() {
    let cache: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Count(2)).build();
    let mut wrapped = WithFactory::new(cache, |k: &u32| -> Result<u32, ()> { Ok(*k * 10) });
    wrapped.entry(1).or_insert().unwrap();
    wrapped.entry(2).or_insert().unwrap();
    let inner = wrapped.into_inner();
    assert_eq!(inner.len(), 2);
}

#[test]
fn or_insert_with_threads_per_call_ctx_through_build_closure() {
    let log: Cell<u32> = Cell::new(0);
    let cache: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Count(4)).build();
    let mut wrapped = WithFactory::new(cache, |k: &u32, multiplier: u32| -> Result<u32, ()> {
        log.set(log.get() + k * multiplier);
        Ok(*k * multiplier)
    });
    let h = wrapped
        .entry(3)
        .or_insert_with(|ctor, k| ctor(k, 10))
        .unwrap();
    assert_eq!(*h, 30);
    assert_eq!(log.get(), 30);
    let h2 = wrapped
        .entry(3)
        .or_insert_with(|ctor, k| ctor(k, 999))
        .unwrap();
    assert_eq!(*h2, 30);
    assert_eq!(log.get(), 30);
}

#[test]
fn vacant_insert_bypasses_ctor() {
    let cache: Cache<u32, alloc::string::String, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Count(4)).build();
    let mut wrapped = WithFactory::new(cache, |k: &u32| -> Result<alloc::string::String, ()> {
        Ok(alloc::format!("auto-{k}"))
    });
    let h = match wrapped.entry(1) {
        Entry::Occupied(o) => o.into_handle(),
        Entry::Vacant(v) => v.insert(alloc::string::String::from("manual")),
    };
    assert_eq!(&*h, "manual");
    let h2 = wrapped.entry(1).or_insert().unwrap();
    assert_eq!(&*h2, "manual");
}

#[test]
fn acquire_only_queries() {
    let cache: Cache<u32, u32, Lru, HashLookup<u32>> =
        Cache::builder().max_size(MaxSize::Count(4)).build();
    let mut wrapped = WithFactory::new(cache, |k: &u32| -> Result<u32, ()> { Ok(*k * 10) });
    assert!(wrapped.acquire(&1).is_none());
    wrapped.entry(1).or_insert().unwrap();
    assert!(wrapped.acquire(&1).is_some());
}
