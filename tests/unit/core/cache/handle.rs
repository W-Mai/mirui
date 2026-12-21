use super::*;
use alloc::string::String;

#[test]
fn unique_extraction_preserves_shared_owners_and_value_identity() {
    let first = Handle::new(String::from("retained"));
    let second = first.clone();
    assert!(first.ptr_eq(&second));
    let first = first.try_unwrap().unwrap_err();
    assert!(first.ptr_eq(&second));
    first.inner.invalid_set(true);
    drop(second);
    assert_eq!(first.try_unwrap().unwrap(), "retained");
}

#[test]
fn handle_clone_shares_payload_and_bumps_ref_count() {
    let h1 = Handle::new(String::from("hi"));
    assert_eq!(h1.ref_count(), 1);
    let h2 = h1.clone();
    assert_eq!(h1.ref_count(), 2);
    assert_eq!(h2.ref_count(), 2);
    assert_eq!(&*h1, "hi");
    assert_eq!(&*h2, "hi");
    drop(h2);
    assert_eq!(h1.ref_count(), 1);
}

#[test]
fn invalid_flag_is_shared_across_clones() {
    let h1 = Handle::new(42u32);
    let h2 = h1.clone();
    assert!(!h1.is_invalid());
    h1.inner.invalid_set(true);
    assert!(h1.is_invalid());
    assert!(h2.is_invalid());
}
