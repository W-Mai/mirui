use super::*;
use crate::test_support::tracked_allocations;

#[test]
fn slots_preserve_live_identities_and_reserve_mouse_zero() {
    let mut slots = PointerSlots::<u64, 2>::new();
    assert_eq!(
        tracked_allocations(|| {
            assert_eq!(slots.insert(1), Some(1));
            assert_eq!(slots.insert(256), Some(2));
            assert_eq!(slots.insert(1), Some(1));
            assert_eq!(slots.insert(u64::MAX), None);
            assert_eq!(slots.get(256), Some(2));
            assert_eq!(slots.remove(1), Some(1));
            assert_eq!(slots.get(1), None);
            assert_eq!(slots.remove(1), None);
            assert_eq!(slots.insert(u64::MAX), Some(1));
            assert_eq!(slots.get(256), Some(2));
            slots.clear();
            assert_eq!(slots.get(u64::MAX), None);
            assert_eq!(slots.get(256), None);
        }),
        0
    );
}
