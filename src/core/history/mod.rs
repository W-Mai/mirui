//! Generic Undo/Redo history primitives shared across text/code editors, games,
//! canvas tools, forms, and application models (`no_std + alloc`).
//!
//! Two complementary, zero-dependency containers share [`HistorySummary`]:
//! - [`InlineHistory<T, N>`]: fixed-capacity, zero-heap-allocation ring history (`Copy` when
//!   `T: Copy`) for embedded games and compact state snapshots.
//! - [`UndoHistory<E>`]: dynamically bounded, byte-budgeted history supporting edit
//!   coalescing ([`MergeOutcome`]), atomic transaction groups, save-point dirty tracking,
//!   and both [`Undoable`] command objects and closure-driven execution.

mod inline;
mod undo;

pub use inline::{InlineHistory, InlineUndoIter};
pub use undo::{HistoryLimits, MergeOutcome, SnapshotEdit, UndoHistory, Undoable};

/// Compact observable status of an undo/redo history (shared by [`InlineHistory`] and
/// [`UndoHistory`]), suitable for toolbar buttons and unsaved-change (`●`) indicators.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HistorySummary {
    pub can_undo: bool,
    pub can_redo: bool,
    pub undo_len: usize,
    pub redo_len: usize,
    pub is_clean: bool,
}

impl Default for HistorySummary {
    fn default() -> Self {
        Self {
            can_undo: false,
            can_redo: false,
            undo_len: 0,
            redo_len: 0,
            is_clean: true,
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/core/history.rs"]
mod tests;
