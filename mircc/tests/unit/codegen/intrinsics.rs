use super::*;

#[test]
fn lookup() {
    assert_eq!(intrinsic_id("Model::child"), Some(0));
    assert!(intrinsic_id("String::add").is_some());
    assert!(intrinsic_id("str::len").is_some());
    assert!(INTRINSICS.contains(&"fmt::Fixed"));
    assert_eq!(intrinsic_id("nope::nope"), None);
}
