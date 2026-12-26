use super::{InlineHistory, SAVED_NONE};

fn assert_ring_invariants<const N: usize>(h: &InlineHistory<u8, N>) {
    let undo = h.undo_len();
    let redo = h.redo_len();
    assert!(undo <= N);
    assert!(redo <= N);
    assert!(undo + redo <= N);
    if N > 0 {
        assert!(usize::from(h.start) < N);
    } else {
        assert_eq!(h.start, 0);
        assert_eq!(undo, 0);
        assert_eq!(redo, 0);
    }
    if h.saved_offset != SAVED_NONE {
        assert!(usize::from(h.saved_offset) <= undo + redo);
    }
    assert_eq!(h.can_undo(), undo > 0);
    assert_eq!(h.can_redo(), redo > 0);
    assert_eq!(h.is_empty(), undo == 0);
    assert_eq!(h.peek_undo().is_some(), h.can_undo());
    assert_eq!(h.peek_redo().is_some(), h.can_redo());
    assert_eq!(h.undo_entries().len(), undo);
}

#[kani::proof]
#[kani::unwind(8)]
fn proof_inline_history_ring_wraparound_cursor_and_savepoint_invariants() {
    let mut h = InlineHistory::<u8, 4>::new(0);
    let mut current: u8 = kani::any();
    assert_ring_invariants(&h);
    assert!(h.is_clean());

    for _ in 0..6 {
        let op: u8 = kani::any();
        kani::assume(op < 6);
        match op {
            0 => {
                // push
                let next: u8 = kani::any();
                h.push(current);
                current = next;
            }
            1 => {
                // undo (and verify immediate redo round-trip on first chance)
                let before_current = current;
                let before_undo = h.undo_len();
                let before_redo = h.redo_len();
                if let Some(prev) = h.undo(before_current) {
                    assert_eq!(h.undo_len(), before_undo - 1);
                    assert_eq!(h.redo_len(), before_redo + 1);
                    current = prev;
                } else {
                    assert_eq!(before_undo, 0);
                }
            }
            2 => {
                // redo
                let before_undo = h.undo_len();
                let before_redo = h.redo_len();
                if let Some(next) = h.redo(current) {
                    assert_eq!(h.undo_len(), before_undo + 1);
                    assert_eq!(h.redo_len(), before_redo - 1);
                    current = next;
                } else {
                    assert_eq!(before_redo, 0);
                }
            }
            3 => {
                // pop_undo
                if let Some(prev) = h.pop_undo() {
                    current = prev;
                    assert_eq!(h.redo_len(), 0);
                }
            }
            4 => {
                h.mark_saved();
                assert!(h.is_clean());
            }
            _ => {
                h.clear();
                assert!(h.is_empty());
                assert!(!h.can_redo());
                assert!(h.is_clean());
            }
        }
        assert_ring_invariants(&h);
    }

    // Immediate undo -> redo round-trip preserves current state and clean flag.
    if h.can_undo() {
        let saved_clean = h.is_clean();
        let saved_current = current;
        let prev = h.undo(saved_current).expect("can_undo guarantees Some");
        let restored = h.redo(prev).expect("undo guarantees redo");
        assert_eq!(restored, saved_current);
        assert_eq!(h.is_clean(), saved_clean);
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_inline_history_zero_capacity_is_panic_free() {
    let mut h = InlineHistory::<u8, 0>::new(0);
    assert_ring_invariants(&h);
    for _ in 0..3 {
        let op: u8 = kani::any();
        kani::assume(op < 5);
        match op {
            0 => h.push(kani::any()),
            1 => {
                assert!(h.undo(kani::any()).is_none());
            }
            2 => {
                assert!(h.redo(kani::any()).is_none());
            }
            3 => {
                assert!(h.pop_undo().is_none());
            }
            _ => h.clear(),
        }
        assert_ring_invariants(&h);
    }
}
