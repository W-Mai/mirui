use super::AccessCapabilities;

#[test]
fn constructors_do_not_advertise_unimplemented_execution() {
    let raw = AccessCapabilities::raw_surface(true);
    assert!(raw.supports_whole());
    assert!(raw.supports_rows());
    assert!(raw.supports_region());
    assert!(raw.supports_direct_borrow());
    assert!(!raw.supports_units());
    assert!(!raw.supports_progressive());
    assert!(!raw.supports_random_frame());
    assert!(!raw.supports_direct_upload());

    let opaque = AccessCapabilities::raw_surface(false);
    assert!(opaque.supports_direct_borrow());
    assert!(!opaque.supports_whole());
    assert!(!opaque.supports_rows());
    assert!(!opaque.supports_region());

    let encoded = AccessCapabilities::encoded_group(true);
    assert!(encoded.supports_whole());
    assert!(encoded.supports_units());
    assert!(encoded.supports_region());
    assert!(!encoded.supports_rows());
    assert!(!encoded.supports_direct_borrow());
    assert!(!encoded.supports_direct_upload());

    let frames = AccessCapabilities::frames();
    assert!(frames.supports_whole());
    assert!(frames.supports_random_frame());
    assert!(!frames.supports_region());
}
