//! Zero-heap-allocation, fixed-capacity inline ring history with Undo, Redo, and save-point tracking.

use core::iter::FusedIterator;

use super::HistorySummary;

/// Sentinel stored in `saved_offset` when no reachable clean save point exists in the ring.
const SAVED_NONE: u8 = u8::MAX;

/// Fixed-capacity ring history storing up to `N` snapshots inline with **0 heap allocations**,
/// **0 `unsafe`**, and only **4 bytes** of metadata overhead (`N <= 254`).
///
/// - When `T: Copy`, `InlineHistory<T, N>` is itself `Copy` — ideal for embedded `#[model]`
///   structs and games.
/// - Supports both undo-only workflows ([`Self::push`] + [`Self::pop_undo`]) and full
///   Undo/Redo workflows ([`Self::push`] + [`Self::undo`] / [`Self::redo`]) within the same `N`
///   inline slots: undoing stores the caller's `current` snapshot into the vacated redo slot so
///   `undo_len + redo_len <= N` always holds.
#[derive(Clone, Copy, Debug)]
pub struct InlineHistory<T, const N: usize> {
    entries: [T; N],
    start: u8,
    undo_len: u8,
    redo_len: u8,
    /// Reachable clean save point as an `undo_len` offset from `start`, or `SAVED_NONE`.
    saved_offset: u8,
}

impl<T: Copy, const N: usize> InlineHistory<T, N> {
    const CHECK_CAPACITY: () = assert!(
        N < SAVED_NONE as usize,
        "InlineHistory capacity N must be less than u8::MAX (255); use UndoHistory for larger stacks"
    );

    /// Construct an empty history filled with `empty` placeholder slots (`const`-compatible).
    #[must_use]
    pub const fn new(empty: T) -> Self {
        let () = Self::CHECK_CAPACITY;
        Self {
            entries: [empty; N],
            start: 0,
            undo_len: 0,
            redo_len: 0,
            saved_offset: 0,
        }
    }
}

impl<T: Copy + Default, const N: usize> Default for InlineHistory<T, N> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T, const N: usize> InlineHistory<T, N> {
    #[inline]
    const fn slot(&self, offset: usize) -> usize {
        if N == 0 {
            0
        } else {
            (self.start as usize + offset) % N
        }
    }

    /// Maximum number of snapshots retained inline.
    #[inline]
    #[must_use]
    pub const fn capacity(&self) -> usize {
        N
    }

    /// Number of available undo steps.
    #[inline]
    #[must_use]
    pub const fn undo_len(&self) -> usize {
        self.undo_len as usize
    }

    /// Number of available redo steps.
    #[inline]
    #[must_use]
    pub const fn redo_len(&self) -> usize {
        self.redo_len as usize
    }

    /// Alias for [`Self::undo_len`] when used as a simple undo stack.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.undo_len as usize
    }

    /// `true` when there are no available undo steps.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.undo_len == 0
    }

    /// `true` when at least one undo step is available.
    #[inline]
    #[must_use]
    pub const fn can_undo(&self) -> bool {
        self.undo_len > 0
    }

    /// `true` when at least one redo step is available.
    #[inline]
    #[must_use]
    pub const fn can_redo(&self) -> bool {
        self.redo_len > 0
    }

    /// `true` when the current history position matches the last [`Self::mark_saved`] point.
    #[inline]
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.saved_offset != SAVED_NONE && self.saved_offset == self.undo_len
    }

    /// Record the current position as the clean save point.
    #[inline]
    pub fn mark_saved(&mut self) {
        self.saved_offset = self.undo_len;
    }

    /// Compact observable summary of undo/redo/clean state.
    #[inline]
    #[must_use]
    pub const fn summary(&self) -> HistorySummary {
        HistorySummary {
            can_undo: self.can_undo(),
            can_redo: self.can_redo(),
            undo_len: self.undo_len as usize,
            redo_len: self.redo_len as usize,
            is_clean: self.is_clean(),
        }
    }

    /// Discard all undo and redo history and reset the save point to the cleared state.
    #[inline]
    pub fn clear(&mut self) {
        self.start = 0;
        self.undo_len = 0;
        self.redo_len = 0;
        self.saved_offset = 0;
    }

    /// Record the state *before* a mutation, discarding any pending redo tail and evicting the
    /// oldest entry in O(1) when full.
    pub fn push(&mut self, previous_state: T) {
        if self.saved_offset != SAVED_NONE && self.saved_offset > self.undo_len {
            // Branching away from a saved state that lived in the discarded redo tail.
            self.saved_offset = SAVED_NONE;
        }
        self.redo_len = 0;
        if N == 0 {
            self.saved_offset = SAVED_NONE;
            return;
        }
        if usize::from(self.undo_len) == N {
            self.entries[usize::from(self.start)] = previous_state;
            self.start = ((usize::from(self.start) + 1) % N) as u8;
            if self.saved_offset != SAVED_NONE {
                if self.saved_offset == 0 {
                    self.saved_offset = SAVED_NONE;
                } else {
                    self.saved_offset -= 1;
                }
            }
        } else {
            let idx = self.slot(usize::from(self.undo_len));
            self.entries[idx] = previous_state;
            self.undo_len += 1;
        }
    }

    /// Step backward: store `current_state` into the redo slot and return the previous snapshot.
    pub fn undo(&mut self, current_state: T) -> Option<T> {
        if self.undo_len == 0 || N == 0 {
            return None;
        }
        self.undo_len -= 1;
        let idx = self.slot(usize::from(self.undo_len));
        let prev = core::mem::replace(&mut self.entries[idx], current_state);
        self.redo_len += 1;
        Some(prev)
    }

    /// Step forward: store `current_state` into the undo slot and return the next snapshot.
    pub fn redo(&mut self, current_state: T) -> Option<T> {
        if self.redo_len == 0 || N == 0 {
            return None;
        }
        let idx = self.slot(usize::from(self.undo_len));
        let next = core::mem::replace(&mut self.entries[idx], current_state);
        self.undo_len += 1;
        self.redo_len -= 1;
        Some(next)
    }

    /// Pop the most recent undo snapshot without recording a redo entry (undo-only convenience).
    pub fn pop_undo(&mut self) -> Option<T>
    where
        T: Copy,
    {
        if self.undo_len == 0 || N == 0 {
            return None;
        }
        self.undo_len -= 1;
        self.redo_len = 0;
        let idx = self.slot(usize::from(self.undo_len));
        if self.saved_offset != SAVED_NONE && self.saved_offset > self.undo_len {
            self.saved_offset = SAVED_NONE;
        }
        Some(self.entries[idx])
    }

    /// Borrow the most recent undo snapshot without stepping.
    #[inline]
    #[must_use]
    pub fn peek_undo(&self) -> Option<&T> {
        if self.undo_len == 0 || N == 0 {
            return None;
        }
        Some(&self.entries[self.slot(usize::from(self.undo_len - 1))])
    }

    /// Borrow the next redo snapshot without stepping.
    #[inline]
    #[must_use]
    pub fn peek_redo(&self) -> Option<&T> {
        if self.redo_len == 0 || N == 0 {
            return None;
        }
        Some(&self.entries[self.slot(usize::from(self.undo_len))])
    }

    /// Iterate over undo entries from oldest to newest.
    #[inline]
    pub fn undo_entries(&self) -> InlineUndoIter<'_, T, N> {
        InlineUndoIter {
            history: self,
            front: 0,
            back: usize::from(self.undo_len),
        }
    }
}

impl<T: Copy + PartialEq, const N: usize> PartialEq for InlineHistory<T, N> {
    fn eq(&self, other: &Self) -> bool {
        if self.undo_len != other.undo_len
            || self.redo_len != other.redo_len
            || self.saved_offset != other.saved_offset
        {
            return false;
        }
        let active = usize::from(self.undo_len) + usize::from(self.redo_len);
        if N == 0 || active == 0 {
            return true;
        }
        for i in 0..active {
            if self.entries[self.slot(i)] != other.entries[other.slot(i)] {
                return false;
            }
        }
        true
    }
}

impl<T: Copy + Eq, const N: usize> Eq for InlineHistory<T, N> {}

/// Zero-allocation bidirectional iterator over undo entries in [`InlineHistory`].
pub struct InlineUndoIter<'a, T, const N: usize> {
    history: &'a InlineHistory<T, N>,
    front: usize,
    back: usize,
}

impl<'a, T, const N: usize> Iterator for InlineUndoIter<'a, T, N> {
    type Item = &'a T;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.front >= self.back || N == 0 {
            return None;
        }
        let item = &self.history.entries[self.history.slot(self.front)];
        self.front += 1;
        Some(item)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.back.saturating_sub(self.front);
        (rem, Some(rem))
    }
}

impl<'a, T, const N: usize> DoubleEndedIterator for InlineUndoIter<'a, T, N> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.front >= self.back || N == 0 {
            return None;
        }
        self.back -= 1;
        Some(&self.history.entries[self.history.slot(self.back)])
    }
}

impl<T, const N: usize> ExactSizeIterator for InlineUndoIter<'_, T, N> {}
impl<T, const N: usize> FusedIterator for InlineUndoIter<'_, T, N> {}

#[cfg(kani)]
#[path = "../../../proofs/kani/core/history.rs"]
mod kani_proofs;
