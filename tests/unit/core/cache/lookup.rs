use super::*;

fn check<L: Lookup<u32> + Default>() {
    let mut l = L::default();
    assert_eq!(l.get(&1), None);
    l.insert(1, 100);
    l.insert(2, 200);
    assert_eq!(l.get(&1), Some(100));
    assert_eq!(l.get(&2), Some(200));
    assert_eq!(l.len(), 2);
    assert_eq!(l.remove(&1), Some(100));
    assert_eq!(l.get(&1), None);
    assert_eq!(l.len(), 1);
}

#[test]
fn hash_lookup_basic() {
    check::<HashLookup<u32>>();
}
#[test]
fn linear_lookup_basic() {
    check::<LinearLookup<u32>>();
}

#[test]
fn hash_lookup_borrowed_str_query() {
    let mut l = HashLookup::<alloc::string::String>::default();
    l.insert("foo".into(), 7);
    assert_eq!(l.get("foo"), Some(7));
    assert_eq!(l.remove("foo"), Some(7));
    assert_eq!(l.get("foo"), None);
}

#[test]
fn linear_lookup_borrowed_str_query() {
    let mut l = LinearLookup::<alloc::string::String>::default();
    l.insert("foo".into(), 7);
    assert_eq!(l.get("foo"), Some(7));
    assert_eq!(l.remove("foo"), Some(7));
    assert_eq!(l.get("foo"), None);
}
