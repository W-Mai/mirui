use super::*;
use crate::test_support::tracked_allocations;
use alloc::rc::Rc;
use core::cell::Cell;

#[derive(Debug)]
struct Owned(Rc<Cell<usize>>);

impl Drop for Owned {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[derive(Debug, PartialEq, Eq)]
#[repr(align(128))]
struct Aligned([u8; 128]);

#[derive(Debug)]
#[repr(align(64))]
struct SixtyFour([u8; 64]);

#[repr(align(128))]
struct AlignedEmpty;

#[test]
fn typed_layout_shares_zero_sized_and_placement_rules_with_the_arena() {
    let mut arena = PayloadArena::default();
    arena.reserve(16, 8).unwrap();
    arena.try_store([0_u8; 3]).unwrap();
    assert_eq!(
        arena.required::<u64>(),
        PayloadLayout::of::<u64>().required(3)
    );
    assert_eq!(arena.required::<u64>(), Ok((16, 8)));
    assert_eq!(
        PayloadLayout::of::<AlignedEmpty>().required(usize::MAX),
        Ok((0, 1))
    );
    assert_eq!(
        PayloadRequirements::new()
            .include::<AlignedEmpty>(usize::MAX)
            .unwrap()
            .limits(),
        Some((0, 1))
    );
    let mut aligned = PayloadArena::default();
    aligned.reserve(64, 64).unwrap();
    let offset = aligned.try_store(SixtyFour([64; 64])).unwrap();
    // SAFETY: this test owns the single initialized payload at offset.
    let value = unsafe { read_stored::<SixtyFour>(aligned.ptr(offset)) };
    assert_eq!(value.0, [64; 64]);
    aligned.clear();
}

#[test]
fn mixed_alignment_requirements_are_order_independent_and_keep_skewed_counts_compact() {
    const SMALL_FIRST: PayloadRequirements = PayloadRequirements::new()
        .include::<u8>(1000)
        .unwrap()
        .include::<SixtyFour>(1)
        .unwrap();
    let large_first = PayloadRequirements::new()
        .include::<SixtyFour>(1)
        .unwrap()
        .include::<u8>(1000)
        .unwrap();
    assert_eq!(SMALL_FIRST, large_first);
    assert_eq!(SMALL_FIRST.limits(), Some((1127, 64)));
    assert_eq!(
        PayloadRequirements::new()
            .include::<SixtyFour>(1000)
            .unwrap()
            .include::<u8>(1)
            .unwrap()
            .limits(),
        Some((64064, 64))
    );
    assert_eq!(
        PayloadRequirements::new()
            .include::<SixtyFour>(1000)
            .unwrap()
            .limits(),
        Some((64000, 64))
    );
    assert_eq!(
        tracked_allocations(|| {
            let requirements = PayloadRequirements::new()
                .include::<u8>(1000)
                .unwrap()
                .include::<SixtyFour>(1)
                .unwrap();
            assert_eq!(requirements, SMALL_FIRST);
        }),
        0
    );
}

#[test]
fn overflowing_alternate_padding_bound_uses_the_finite_forward_bound() {
    let count = usize::MAX / 2;
    let requirements = PayloadRequirements::new()
        .include::<u8>(count)
        .unwrap()
        .include::<SixtyFour>(1)
        .unwrap();
    assert!(requirements.count.checked_mul(64).is_none());
    assert_eq!(requirements.limits(), Some((count + 127, 64)));
}

#[test]
fn bounded_storage_keeps_existing_values_and_returns_rejected_ownership() {
    let drops = Rc::new(Cell::new(0));
    let mut arena = PayloadArena::default();
    arena
        .reserve(size_of::<Owned>(), align_of::<Owned>())
        .unwrap();
    let first = arena.try_store(Owned(drops.clone())).unwrap();
    let before = arena.len;
    let (error, rejected) = arena.try_store(Owned(drops.clone())).unwrap_err();
    assert_eq!(
        error,
        PayloadError::Capacity {
            required: size_of::<Owned>() * 2,
            available: size_of::<Owned>(),
        }
    );
    assert_eq!(arena.len, before);
    assert_eq!(drops.get(), 0);
    drop(rejected);
    // SAFETY: first is the single unread Owned slot.
    unsafe { drop_stored::<Owned>(arena.ptr(first)) };
    arena.clear();
    assert_eq!(drops.get(), 2);
}

#[test]
fn alignment_failure_is_non_mutating_and_reservation_preserves_live_data() {
    let mut arena = PayloadArena::default();
    arena.reserve(256, 1).unwrap();
    let first = arena.try_store(7u8).unwrap();
    let (error, value) = arena.try_store(Aligned([3; 128])).unwrap_err();
    assert_eq!(
        error,
        PayloadError::Alignment {
            required: 128,
            available: 1
        }
    );
    assert_eq!(arena.len, 1);
    arena.reserve(128, 128).unwrap();
    assert_eq!(arena.capacity(), 256);
    let aligned = arena.try_store(value).unwrap();
    assert_eq!(aligned, 128);
    assert_eq!(arena.ptr(aligned) as usize % 128, 0);
    // SAFETY: each read consumes exactly its own stored type and slot.
    unsafe {
        assert_eq!(read_stored::<u8>(arena.ptr(first)), 7);
        assert_eq!(
            read_stored::<Aligned>(arena.ptr(aligned)),
            Aligned([3; 128])
        );
    }
    arena.clear();
}

#[test]
fn bounded_writes_rejection_and_clear_never_allocate() {
    let mut arena = PayloadArena::default();
    arena.reserve(16, align_of::<u32>()).unwrap();
    let allocations = tracked_allocations(|| {
        for _ in 0..32 {
            let offsets = core::array::from_fn::<_, 4, _>(|i| arena.try_store(i as u32).unwrap());
            assert!(arena.try_store(9u32).is_err());
            for (i, offset) in offsets.into_iter().enumerate() {
                // SAFETY: each slot contains one unread u32.
                assert_eq!(unsafe { read_stored::<u32>(arena.ptr(offset)) }, i as u32);
            }
            arena.clear();
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!(arena.capacity(), 16);
}

#[test]
fn invalid_reservations_keep_allocation_and_values_intact() {
    let mut arena = PayloadArena::default();
    arena.reserve(8, 8).unwrap();
    let offset = arena.try_store(19u64).unwrap();
    let pointer = arena.data;
    assert_eq!(arena.reserve(16, 3), Err(PayloadError::InvalidLayout));
    assert_eq!(
        arena.reserve(usize::MAX, 8),
        Err(PayloadError::InvalidLayout)
    );
    assert_eq!(arena.data, pointer);
    assert_eq!(arena.capacity(), 8);
    assert_eq!(arena.len, 8);
    // SAFETY: offset is the single unread u64.
    assert_eq!(unsafe { read_stored::<u64>(arena.ptr(offset)) }, 19);
    arena.clear();
}

#[test]
fn zero_sized_values_need_no_storage_even_with_large_alignment() {
    #[derive(Debug)]
    #[repr(align(256))]
    struct Empty;
    let mut arena = PayloadArena::default();
    assert_eq!(size_of::<Empty>(), 0);
    let allocations = tracked_allocations(|| {
        let offset = arena.try_store(Empty).unwrap();
        // SAFETY: this is one logical Empty, not an allocated byte slot.
        unsafe { drop_stored::<Empty>(arena.ptr(offset)) };
        arena.clear();
    });
    assert_eq!(allocations, 0);
    assert_eq!(arena.capacity(), 0);
}
