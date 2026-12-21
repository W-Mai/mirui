use super::*;

#[test]
fn table_is_sorted_and_unique() {
    for pair in INTRINSICS.windows(2) {
        assert!(pair[0] < pair[1], "{} !< {}", pair[0], pair[1]);
    }
    assert_eq!(INTRINSICS.len(), TABLE.len());
    // Every model intrinsic is classified for read-only runs.
    for name in INTRINSICS.iter().filter(|n| n.starts_with("Model")) {
        assert!(
            MODEL_WRITES.contains(name) != MODEL_READS.contains(name),
            "{name} is classified once"
        );
    }
}

#[test]
fn ids_resolve_by_name() {
    assert_eq!(intrinsic_id("Model::child"), Some(0));
    assert_eq!(
        intrinsic_id("vec::push_handle"),
        Some(TABLE.len() as u16 - 1)
    );
    assert_eq!(intrinsic_id("str::nope"), None);
}
