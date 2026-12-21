use super::{SlotAllocator, SlotId};

#[test]
fn reused_slots_reject_stale_generation() {
    let mut slots = SlotAllocator::default();
    let first = slots.allocate();
    assert!(slots.release(first));
    let second = slots.allocate();
    assert_eq!(first.slot, second.slot);
    assert_ne!(first.generation, second.generation);
    assert!(!slots.release(first));
    assert!(slots.release(second));
}

#[test]
fn exhausted_generation_retires_slot() {
    let mut slots = SlotAllocator::default();
    let first = slots.allocate();
    slots.states[first.slot as usize].generation = u32::MAX - 1;
    let near_exhaustion = SlotId {
        slot: first.slot,
        generation: u32::MAX - 1,
    };
    assert!(slots.release(near_exhaustion));

    let last = slots.allocate();
    assert_eq!(last.slot, first.slot);
    assert_eq!(last.generation, u32::MAX);
    assert!(slots.release(last));
    assert!(!slots.is_live(last));
    assert!(!slots.release(last));

    let next = slots.allocate();
    assert_ne!(next.slot, first.slot);
    assert!(!slots.is_live(first));
}
