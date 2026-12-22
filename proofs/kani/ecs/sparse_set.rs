use super::{DenseIndex, SparseSet};
use crate::ecs::entity::Entity;

#[kani::proof]
fn proof_dense_index_roundtrip_and_niche_size() {
    assert_eq!(core::mem::size_of::<Option<DenseIndex>>(), 4);
    let idx: u32 = kani::any();
    kani::assume(idx < u32::MAX);
    let dense = DenseIndex::new(idx as usize);
    assert_eq!(dense.get(), idx as usize);
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_sparse_set_remove_preserves_bijection() {
    let mut set = SparseSet::<u8>::new();
    set.reserve_entities(1, 2);

    let g0: u32 = kani::any();
    let g1: u32 = kani::any();
    kani::assume(g0 < 2 && g1 < 2);
    let e0 = Entity {
        id: 0,
        generation: g0,
    };
    let e1 = Entity {
        id: 1,
        generation: g1,
    };
    let v0: u8 = kani::any();
    let v1: u8 = kani::any();
    set.insert(e0, v0);
    set.insert(e1, v1);

    // Covers swap-remove (id 0), tail-pop (id 1), and stale-generation rejection.
    let target_id: u32 = kani::any();
    let target_gen: u32 = kani::any();
    kani::assume(target_id < 2 && target_gen < 2);
    let target = Entity {
        id: target_id,
        generation: target_gen,
    };

    let expected = if target == e0 {
        Some(v0)
    } else if target == e1 {
        Some(v1)
    } else {
        None
    };
    let removed = set.remove(target);
    assert_eq!(removed, expected);
    assert!(!set.contains(target));
    assert!(set.get(target).is_none());

    // Surviving entity keeps its exact value, bijection, and generation guard.
    assert_eq!(set.dense.len(), set.data.len());
    for dense_idx in 0..set.dense.len() {
        let entity = set.dense[dense_idx];
        let slot = entity.id as usize;
        assert_eq!(set.sparse[slot].map(DenseIndex::get), Some(dense_idx));
        assert!(set.contains(entity));
        let stale = Entity {
            id: entity.id,
            generation: entity.generation ^ 1,
        };
        assert!(!set.contains(stale));
        assert!(set.get(stale).is_none());
    }
    if target == e0 {
        assert_eq!(set.len(), 1);
        assert_eq!(set.get(e1), Some(&v1));
    } else if target == e1 {
        assert_eq!(set.len(), 1);
        assert_eq!(set.get(e0), Some(&v0));
    } else {
        assert_eq!(set.len(), 2);
        assert_eq!(set.get(e0), Some(&v0));
        assert_eq!(set.get(e1), Some(&v1));
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_sparse_set_parts_matches_safe_accessors() {
    let mut set = SparseSet::<u8>::new();
    set.reserve_entities(1, 2);

    let g0: u32 = kani::any();
    let g1: u32 = kani::any();
    kani::assume(g0 < 2 && g1 < 2);
    let e0 = Entity {
        id: 0,
        generation: g0,
    };
    let e1 = Entity {
        id: 1,
        generation: g1,
    };
    let v0: u8 = kani::any();
    let v1: u8 = kani::any();
    set.insert(e0, v0);
    set.insert(e1, v1);

    let probe_id: u32 = kani::any();
    let probe_gen: u32 = kani::any();
    kani::assume(probe_id < 3 && probe_gen < 2);
    let probe = Entity {
        id: probe_id,
        generation: probe_gen,
    };

    // SAFETY: `set` is not mutated while `parts` is alive and only shared reads occur.
    let parts = unsafe { set.parts() };
    assert_eq!(parts.len(), set.len());
    assert_eq!(parts.contains(probe), set.contains(probe));
    assert_eq!(
        unsafe { parts.get(probe).copied() },
        set.get(probe).copied()
    );

    let idx: usize = kani::any();
    kani::assume(idx < parts.len());
    assert_eq!(unsafe { parts.entity_unchecked(idx) }, set.entities()[idx]);
}
