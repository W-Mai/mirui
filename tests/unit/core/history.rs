use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::*;

#[test]
fn inline_history_ring_wraparound_undo_redo_savepoint_and_zero_alloc() {
    let mut h: InlineHistory<u32, 3> = InlineHistory::new(0);
    assert!(h.is_clean());
    assert!(!h.can_undo());
    assert!(!h.can_redo());

    let allocs = crate::test_support::tracked_allocations(|| {
        // S0 -> S1 -> S2 -> S3 -> S4 (capacity 3 evicts S0).
        h.push(0);
        h.push(1);
        h.push(2);
        assert_eq!(h.undo_len(), 3);
        let mut iter = h.undo_entries().copied();
        assert_eq!(
            [iter.next(), iter.next(), iter.next(), iter.next()],
            [Some(0), Some(1), Some(2), None]
        );
        h.push(3); // evicts 0
        assert_eq!(h.undo_len(), 3);
        assert!(!h.is_clean());

        // Mark S4 as saved.
        h.mark_saved();
        assert!(h.is_clean());

        // Undo S4 -> S3 -> S2 -> S1 using exact same 3 slots!
        assert_eq!(h.undo(4), Some(3));
        assert!(!h.is_clean());
        assert_eq!(h.undo_len(), 2);
        assert_eq!(h.redo_len(), 1);
        assert_eq!(h.undo(3), Some(2));
        assert_eq!(h.undo(2), Some(1));
        assert_eq!(h.undo(1), None);
        assert_eq!(h.redo_len(), 3);

        // Redo all the way back to S4 -> clean again!
        assert_eq!(h.redo(1), Some(2));
        assert_eq!(h.redo(2), Some(3));
        assert!(!h.is_clean());
        assert_eq!(h.redo(3), Some(4));
        assert!(h.is_clean());
        assert_eq!(h.redo(4), None);

        // Undo once and branch -> saved S4 in discarded redo tail -> never clean again!
        assert_eq!(h.undo(4), Some(3));
        h.push(3); // S3 -> S99
        assert!(!h.can_redo());
        assert!(!h.is_clean());
        assert_eq!(h.undo(99), Some(3));
        assert!(!h.is_clean());
    });
    assert_eq!(allocs, 0, "InlineHistory must perform 0 heap allocations");
}

#[test]
fn inline_history_zero_capacity_and_undo_entries_roundtrip() {
    let mut empty: InlineHistory<u8, 0> = InlineHistory::new(0);
    assert!(empty.is_clean());
    empty.push(7);
    assert!(!empty.is_clean());
    assert_eq!(empty.undo(8), None);
    assert_eq!(empty.redo(8), None);
    assert_eq!(empty.pop_undo(), None);

    let mut ring: InlineHistory<u16, 4> = InlineHistory::new(0);
    for v in 10..=15 {
        ring.push(v);
    }
    let mut restored: InlineHistory<u16, 4> = InlineHistory::new(0);
    for &entry in ring.undo_entries() {
        restored.push(entry);
    }
    restored.mark_saved();
    assert_eq!(restored.pop_undo(), Some(15));
    assert_eq!(restored.pop_undo(), Some(14));
    assert_eq!(restored.pop_undo(), Some(13));
    assert_eq!(restored.pop_undo(), Some(12));
    assert_eq!(restored.pop_undo(), None);
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DeltaOp {
    delta: i32,
    fail_on_undo: bool,
    fail_on_apply: bool,
    extra_bytes: usize,
}

impl Undoable<i32> for DeltaOp {
    type Error = &'static str;

    fn apply(&mut self, target: &mut i32) -> Result<(), Self::Error> {
        if self.fail_on_apply {
            return Err("apply failed");
        }
        *target += self.delta;
        Ok(())
    }

    fn undo(&mut self, target: &mut i32) -> Result<(), Self::Error> {
        if self.fail_on_undo {
            return Err("undo failed");
        }
        *target -= self.delta;
        Ok(())
    }

    fn try_merge(&mut self, next: Self) -> MergeOutcome<Self> {
        if self.delta.signum() == next.delta.signum()
            || (self.delta + next.delta == 0 && !next.fail_on_undo)
        {
            self.delta += next.delta;
            if self.delta == 0 {
                MergeOutcome::Cancelled
            } else {
                MergeOutcome::Merged
            }
        } else {
            MergeOutcome::Separate(next)
        }
    }

    fn memory_bytes(&self) -> usize {
        core::mem::size_of::<Self>() + self.extra_bytes
    }
}

#[test]
fn undo_history_coalesces_cancels_respects_savepoint_and_groups() {
    let limits = HistoryLimits::new()
        .with_max_entries(Some(10))
        .with_max_bytes(Some(4096))
        .with_merge_window_ms(Some(500));
    let mut hist: UndoHistory<DeltaOp> = UndoHistory::new(limits);
    let mut val = 0i32;

    // Two edits within 500ms merge into 1 entry.
    hist.apply(
        &mut val,
        DeltaOp {
            delta: 3,
            fail_on_undo: false,
            fail_on_apply: false,
            extra_bytes: 0,
        },
        Some(100),
    )
    .unwrap();
    hist.apply(
        &mut val,
        DeltaOp {
            delta: 4,
            fail_on_undo: false,
            fail_on_apply: false,
            extra_bytes: 0,
        },
        Some(300),
    )
    .unwrap();
    assert_eq!(val, 7);
    assert_eq!(hist.undo_len(), 1);

    // Save at val == 7: must seal so the next edit at +50ms does NOT merge across savepoint!
    hist.mark_saved();
    assert!(hist.is_clean());
    hist.apply(
        &mut val,
        DeltaOp {
            delta: 2,
            fail_on_undo: false,
            fail_on_apply: false,
            extra_bytes: 0,
        },
        Some(350),
    )
    .unwrap();
    assert_eq!(val, 9);
    assert_eq!(hist.undo_len(), 2);
    assert!(!hist.is_clean());

    // Cancelling edit (+2 then -2) removes top entry and returns directly to saved clean state!
    hist.apply(
        &mut val,
        DeltaOp {
            delta: -2,
            fail_on_undo: false,
            fail_on_apply: false,
            extra_bytes: 0,
        },
        Some(400),
    )
    .unwrap();
    assert_eq!(val, 7);
    assert_eq!(hist.undo_len(), 1);
    assert!(hist.is_clean());

    // Nested atomic group folds multiple edits into 1 undo step.
    hist.group(|h| {
        h.apply(
            &mut val,
            DeltaOp {
                delta: 10,
                fail_on_undo: false,
                fail_on_apply: false,
                extra_bytes: 0,
            },
            Some(1000),
        )
        .unwrap();
        h.group(|inner| {
            inner
                .apply(
                    &mut val,
                    DeltaOp {
                        delta: 20,
                        fail_on_undo: false,
                        fail_on_apply: false,
                        extra_bytes: 0,
                    },
                    Some(1001),
                )
                .unwrap();
        });
    });
    assert_eq!(val, 37);
    assert_eq!(hist.undo_len(), 2);
    assert_eq!(hist.undo(&mut val), Ok(true));
    assert_eq!(val, 7);
    assert!(hist.is_clean());
    assert_eq!(hist.redo(&mut val), Ok(true));
    assert_eq!(val, 37);
}

#[test]
fn undo_history_byte_eviction_group_rollback_and_snapshot_edit() {
    // 1. Byte budget FIFO eviction.
    let limits = HistoryLimits::UNBOUNDED.with_max_bytes(Some(100));
    let mut hist: UndoHistory<DeltaOp> = UndoHistory::new(limits);
    let mut val = 0;
    for i in 0..5 {
        hist.seal();
        hist.apply(
            &mut val,
            DeltaOp {
                delta: 1,
                fail_on_undo: false,
                fail_on_apply: false,
                extra_bytes: 30,
            },
            Some(i * 1000),
        )
        .unwrap();
    }
    assert!(hist.total_bytes() <= 100);
    assert!(hist.undo_len() < 5);

    // 2. Partial group undo failure rolls back already-undone items and preserves cursor.
    let mut g_hist: UndoHistory<DeltaOp> = UndoHistory::new(HistoryLimits::UNBOUNDED);
    let mut g_val = 100;
    g_hist.begin_group();
    g_hist
        .apply(
            &mut g_val,
            DeltaOp {
                delta: 5,
                fail_on_undo: true,
                fail_on_apply: false,
                extra_bytes: 0,
            },
            None,
        )
        .unwrap();
    g_hist
        .apply(
            &mut g_val,
            DeltaOp {
                delta: 7,
                fail_on_undo: false,
                fail_on_apply: false,
                extra_bytes: 0,
            },
            None,
        )
        .unwrap();
    g_hist.end_group();
    assert_eq!(g_val, 112);
    assert_eq!(g_hist.undo(&mut g_val), Err("undo failed"));
    assert_eq!(g_val, 112, "failed group undo must roll back target state");
    assert_eq!(g_hist.undo_len(), 1, "failed group undo must keep cursor");

    // 3. SnapshotEdit convenience adapter for arbitrary Clone models.
    let mut snap_hist: UndoHistory<SnapshotEdit<Vec<String>>> =
        UndoHistory::new(HistoryLimits::UNBOUNDED);
    let mut state = vec![String::from("init")];
    let before = state.clone();
    let next = vec![String::from("init"), String::from("added")];
    snap_hist
        .apply(&mut state, SnapshotEdit::new(before, next), None)
        .unwrap();
    assert_eq!(state.len(), 2);
    assert_eq!(snap_hist.undo(&mut state), Ok(true));
    assert_eq!(state, vec![String::from("init")]);
    assert_eq!(snap_hist.redo(&mut state), Ok(true));
    assert_eq!(state.len(), 2);
}

#[test]
fn history_summary_default_inline_logical_eq_and_undo_savepoint_edges() {
    // 1. Default HistorySummary must report `is_clean == true`.
    assert!(HistorySummary::default().is_clean);

    // 2. InlineHistory PartialEq compares logical active entries, ignoring cleared/wrapped slots.
    let mut a: InlineHistory<u32, 3> = InlineHistory::new(0);
    let mut b: InlineHistory<u32, 3> = InlineHistory::new(0);
    a.push(1);
    a.push(2);
    a.push(3);
    a.push(4); // wraps ring start
    a.clear();
    assert_eq!(a, b, "cleared wrapped ring must equal fresh empty ring");

    a.push(10);
    a.push(20);
    b.push(10);
    b.push(20);
    assert_eq!(
        a, b,
        "rings with identical logical entries at different offsets must compare equal"
    );

    // 3. Redo-tail eviction (`cursor == 0`) preserves a reachable savepoint at `cursor`, and
    //    clears an evicted savepoint that lived at the popped redo tail.
    let mut hist: UndoHistory<DeltaOp> = UndoHistory::new(HistoryLimits::UNBOUNDED);
    let mut val = 0;
    for i in 0..2 {
        hist.seal();
        hist.apply(
            &mut val,
            DeltaOp {
                delta: 1,
                fail_on_undo: false,
                fail_on_apply: false,
                extra_bytes: 0,
            },
            Some(i * 1000),
        )
        .unwrap();
    }
    assert_eq!(hist.undo(&mut val), Ok(true));
    assert_eq!(hist.undo(&mut val), Ok(true));
    hist.mark_saved(); // saved at pos 0 (`cursor == 0`, `redo_len == 2`)
    assert!(hist.is_clean());
    hist.set_limits(HistoryLimits::UNBOUNDED.with_max_entries(Some(1)));
    assert_eq!(hist.redo_len(), 1);
    assert!(
        hist.is_clean(),
        "evicting only the far redo tail must preserve savepoint at cursor 0"
    );

    let mut hist2: UndoHistory<DeltaOp> = UndoHistory::new(HistoryLimits::UNBOUNDED);
    let mut val2 = 0;
    for i in 0..2 {
        hist2.seal();
        hist2
            .apply(
                &mut val2,
                DeltaOp {
                    delta: 1,
                    fail_on_undo: false,
                    fail_on_apply: false,
                    extra_bytes: 0,
                },
                Some(i * 1000),
            )
            .unwrap();
    }
    hist2.mark_saved(); // saved at pos 2 (far redo tail after undoing twice)
    assert_eq!(hist2.undo(&mut val2), Ok(true));
    assert_eq!(hist2.undo(&mut val2), Ok(true));
    hist2.set_limits(HistoryLimits::UNBOUNDED.with_max_entries(Some(1)));
    assert_eq!(hist2.redo_len(), 1);
    assert_eq!(hist2.redo(&mut val2), Ok(true));
    assert!(
        !hist2.is_clean(),
        "savepoint on evicted redo tail must be invalidated"
    );

    // 4. mark_saved() inside a non-empty group must not mark the post-group state falsely clean.
    let mut ghist: UndoHistory<DeltaOp> = UndoHistory::new(HistoryLimits::UNBOUNDED);
    let mut gv = 0;
    ghist.begin_group();
    ghist
        .apply(
            &mut gv,
            DeltaOp {
                delta: 1,
                fail_on_undo: false,
                fail_on_apply: false,
                extra_bytes: 0,
            },
            None,
        )
        .unwrap();
    ghist.mark_saved();
    ghist
        .apply(
            &mut gv,
            DeltaOp {
                delta: 2,
                fail_on_undo: false,
                fail_on_apply: false,
                extra_bytes: 0,
            },
            None,
        )
        .unwrap();
    ghist.end_group();
    assert!(
        !ghist.is_clean(),
        "mark_saved mid-group must not claim the later post-group state is clean"
    );
}
