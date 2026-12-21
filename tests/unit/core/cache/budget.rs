use super::*;
use alloc::vec;

#[test]
fn vec_cache_size_matches_byte_count() {
    let v: alloc::vec::Vec<u32> = vec![1, 2, 3];
    assert_eq!(v.cache_size(), 12);
}

#[test]
fn refcell_delegates_to_inner() {
    let c = core::cell::RefCell::new(alloc::string::String::from("hello"));
    assert_eq!(c.cache_size(), 5);
}
