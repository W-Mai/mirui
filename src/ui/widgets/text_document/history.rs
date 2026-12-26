//! Reversible text edit entries backed by [`crate::core::history::UndoHistory`].

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::core::history::MergeOutcome;

/// One atomic UTF-8 byte replacement inside a [`TextEditEntry`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEditPatch {
    pub start: usize,
    pub deleted: String,
    pub inserted: String,
}

impl TextEditPatch {
    /// Estimate the heap and inline memory footprint of this patch in bytes.
    #[inline]
    pub fn memory_bytes(&self) -> usize {
        core::mem::size_of::<Self>() + self.deleted.capacity() + self.inserted.capacity()
    }
}

/// Semantic edit class controlling typing/deletion burst coalescing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextEditKind {
    Insert,
    Delete,
    #[default]
    Other,
}

/// One undoable/redoable transaction stored in [`super::TextDocument`]'s [`crate::core::history::UndoHistory`].
///
/// Supports both single-cursor edits (with word-boundary typing/backspace coalescing) and
/// multi-patch atomic transactions (multi-cursor edits, indent/outdent blocks, replace-all).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEditEntry {
    /// Forward patches applied sequentially during initial edit / redo (reverted in reverse on undo).
    pub patches: Vec<TextEditPatch>,
    /// Optional directed selection pairs `(anchor, cursor)` before the transaction.
    pub before_selections: Vec<(usize, usize)>,
    /// Optional directed selection pairs `(anchor, cursor)` after the transaction.
    pub after_selections: Vec<(usize, usize)>,
    pub kind: TextEditKind,
}

impl TextEditEntry {
    /// Construct a single-patch edit transaction with before/after cursor metadata.
    #[must_use]
    pub fn single(
        patch: TextEditPatch,
        kind: TextEditKind,
        before_selections: Vec<(usize, usize)>,
        after_selections: Vec<(usize, usize)>,
    ) -> Self {
        Self {
            patches: vec![patch],
            before_selections,
            after_selections,
            kind,
        }
    }

    /// Construct a multi-patch atomic edit transaction (e.g. multi-cursor or replace-all).
    #[must_use]
    pub fn batch(
        patches: Vec<TextEditPatch>,
        before_selections: Vec<(usize, usize)>,
        after_selections: Vec<(usize, usize)>,
    ) -> Self {
        Self {
            patches,
            before_selections,
            after_selections,
            kind: TextEditKind::Other,
        }
    }

    /// Estimate the total memory footprint of this transaction in bytes for history eviction.
    #[must_use]
    pub fn memory_bytes(&self) -> usize {
        let patch_bytes: usize = self.patches.iter().map(TextEditPatch::memory_bytes).sum();
        core::mem::size_of::<Self>()
            + patch_bytes
            + (self.before_selections.capacity() + self.after_selections.capacity())
                * core::mem::size_of::<(usize, usize)>()
    }

    /// Coalesce contiguous single-patch typing or deletion bursts without crossing newlines or
    /// whitespace->word transitions.
    pub fn try_merge(&mut self, next: Self) -> MergeOutcome<Self> {
        if self.patches.len() != 1 || next.patches.len() != 1 || self.kind != next.kind {
            return MergeOutcome::Separate(next);
        }
        match self.kind {
            TextEditKind::Insert => {
                let prev_p = &mut self.patches[0];
                let next_p = &next.patches[0];
                if !prev_p.deleted.is_empty()
                    || !next_p.deleted.is_empty()
                    || next_p.inserted.is_empty()
                    || next_p.inserted.contains('\n')
                    || prev_p.inserted.contains('\n')
                    || prev_p.start.checked_add(prev_p.inserted.len()) != Some(next_p.start)
                {
                    return MergeOutcome::Separate(next);
                }
                // Start a fresh undo word after transitioning from trailing whitespace to non-whitespace.
                let prev_ends_ws = prev_p
                    .inserted
                    .chars()
                    .last()
                    .is_some_and(char::is_whitespace);
                let next_starts_ws = next_p
                    .inserted
                    .chars()
                    .next()
                    .is_some_and(char::is_whitespace);
                if prev_ends_ws && !next_starts_ws {
                    return MergeOutcome::Separate(next);
                }
                prev_p.inserted.push_str(&next_p.inserted);
                self.after_selections = next.after_selections;
                MergeOutcome::Merged
            }
            TextEditKind::Delete => {
                let prev_p = &mut self.patches[0];
                let next_p = &next.patches[0];
                if !prev_p.inserted.is_empty()
                    || !next_p.inserted.is_empty()
                    || next_p.deleted.is_empty()
                    || next_p.deleted.contains('\n')
                    || prev_p.deleted.contains('\n')
                {
                    return MergeOutcome::Separate(next);
                }
                if next_p.start.checked_add(next_p.deleted.len()) == Some(prev_p.start) {
                    // Consecutive Backspace moving leftwards.
                    let mut combined =
                        String::with_capacity(next_p.deleted.len() + prev_p.deleted.len());
                    combined.push_str(&next_p.deleted);
                    combined.push_str(&prev_p.deleted);
                    prev_p.deleted = combined;
                    prev_p.start = next_p.start;
                    self.after_selections = next.after_selections;
                    MergeOutcome::Merged
                } else if next_p.start == prev_p.start {
                    // Consecutive Delete eating rightwards at the same offset.
                    prev_p.deleted.push_str(&next_p.deleted);
                    self.after_selections = next.after_selections;
                    MergeOutcome::Merged
                } else {
                    MergeOutcome::Separate(next)
                }
            }
            TextEditKind::Other => MergeOutcome::Separate(next),
        }
    }
}
