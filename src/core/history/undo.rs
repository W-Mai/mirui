//! Generic, byte-budgeted, transaction-coalescing Undo/Redo history (`no_std + alloc`).

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use super::HistorySummary;

/// Outcome of attempting to coalesce a new edit onto the preceding undo entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeOutcome<E> {
    /// Absorbed into the previous entry (e.g. consecutive keystrokes or continuous drag delta).
    Merged,
    /// Kept as a separate entry on the undo stack.
    Separate(E),
    /// The two edits cancelled each other out cleanly (e.g. insert `'a'` then delete `'a'`).
    Cancelled,
}

/// Reversible edit command or patch operating on target `T`.
///
/// Implement for compact delta patches (text edits, canvas stroke ops, graph mutations), or use
/// [`SnapshotEdit<S>`] for small `Clone` state models.
pub trait Undoable<T: ?Sized> {
    type Error;

    /// Apply this edit forward (initial execution or redo).
    fn apply(&mut self, target: &mut T) -> Result<(), Self::Error>;

    /// Revert this edit backward (undo).
    fn undo(&mut self, target: &mut T) -> Result<(), Self::Error>;

    /// Optional coalescing hook called when a new edit arrives within `merge_window_ms` on an
    /// unsealed single entry. Default keeps edits separate.
    fn try_merge(&mut self, next: Self) -> MergeOutcome<Self>
    where
        Self: Sized,
    {
        MergeOutcome::Separate(next)
    }

    /// Estimated memory footprint in bytes used to enforce [`HistoryLimits::max_bytes`].
    fn memory_bytes(&self) -> usize
    where
        Self: Sized,
    {
        core::mem::size_of::<Self>()
    }
}

/// Convenience [`Undoable`] adapter storing pre/post state snapshots for small `Clone` models.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotEdit<S> {
    pub before: S,
    pub after: S,
}

impl<S> SnapshotEdit<S> {
    /// Pair the state snapshot before and after a mutation.
    #[inline]
    pub const fn new(before: S, after: S) -> Self {
        Self { before, after }
    }
}

impl<S: Clone> Undoable<S> for SnapshotEdit<S> {
    type Error = core::convert::Infallible;

    fn apply(&mut self, target: &mut S) -> Result<(), Self::Error> {
        *target = self.after.clone();
        Ok(())
    }

    fn undo(&mut self, target: &mut S) -> Result<(), Self::Error> {
        *target = self.before.clone();
        Ok(())
    }
}

/// Retention and coalescing limits for [`UndoHistory`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryLimits {
    /// Maximum number of retained undo/redo entries (`None` = unlimited).
    pub max_entries: Option<usize>,
    /// Maximum estimated memory footprint in bytes (`None` = unlimited).
    pub max_bytes: Option<usize>,
    /// Maximum elapsed milliseconds for coalescing adjacent edits (`None` = no time window cap).
    pub merge_window_ms: Option<u64>,
}

impl HistoryLimits {
    /// Unlimited entries/bytes with no automatic time cap.
    pub const UNBOUNDED: Self = Self {
        max_entries: None,
        max_bytes: None,
        merge_window_ms: None,
    };

    /// Sensible default for code/text editors: 512 transactions, 256 KiB byte cap, 500ms typing burst window.
    pub const EDITOR_DEFAULT: Self = Self {
        max_entries: Some(512),
        max_bytes: Some(256 * 1024),
        merge_window_ms: Some(500),
    };

    /// Create limits initialized to [`Self::EDITOR_DEFAULT`].
    #[must_use]
    pub const fn new() -> Self {
        Self::EDITOR_DEFAULT
    }

    /// Set the maximum number of retained undo/redo entries (`None` = unlimited).
    #[must_use]
    pub const fn with_max_entries(mut self, max_entries: Option<usize>) -> Self {
        self.max_entries = max_entries;
        self
    }

    /// Set the maximum estimated memory budget in bytes (`None` = unlimited).
    #[must_use]
    pub const fn with_max_bytes(mut self, max_bytes: Option<usize>) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    /// Set the coalescing time window in milliseconds (`None` = no time cap).
    #[must_use]
    pub const fn with_merge_window_ms(mut self, merge_window_ms: Option<u64>) -> Self {
        self.merge_window_ms = merge_window_ms;
        self
    }
}

impl Default for HistoryLimits {
    fn default() -> Self {
        Self::EDITOR_DEFAULT
    }
}

#[derive(Clone, Debug)]
enum EntryPayload<E> {
    Single(E),
    Group(Vec<E>),
}

#[derive(Clone, Debug)]
struct StoredEntry<E> {
    payload: EntryPayload<E>,
    bytes: usize,
    timestamp_ms: Option<u64>,
}

/// Generic, byte-budgeted, transaction-coalescing Undo/Redo stack (`no_std + alloc`).
///
/// Works for any domain: text/code editors, canvas tools, node graphs, forms, and `#[model]`
/// state trees. Supports both [`Undoable<T>`] command execution and closure-based
/// [`Self::undo_with`] / [`Self::redo_with`] driving.
#[derive(Clone, Debug)]
pub struct UndoHistory<E> {
    entries: VecDeque<StoredEntry<E>>,
    cursor: usize,
    base_pos: u64,
    saved_pos: Option<u64>,
    total_bytes: usize,
    limits: HistoryLimits,
    sealed: bool,
    group_depth: u32,
    active_group: Vec<E>,
    active_group_bytes: usize,
    active_group_ts: Option<u64>,
}

impl<E> Default for UndoHistory<E> {
    fn default() -> Self {
        Self::new(HistoryLimits::default())
    }
}

impl<E> UndoHistory<E> {
    /// Construct an empty history with the specified retention and coalescing limits.
    #[must_use]
    pub fn new(limits: HistoryLimits) -> Self {
        Self {
            entries: VecDeque::new(),
            cursor: 0,
            base_pos: 0,
            saved_pos: Some(0),
            total_bytes: 0,
            limits,
            sealed: true,
            group_depth: 0,
            active_group: Vec::new(),
            active_group_bytes: 0,
            active_group_ts: None,
        }
    }

    #[inline]
    const fn current_pos(&self) -> u64 {
        self.base_pos.saturating_add(self.cursor as u64)
    }

    /// Return the active retention and coalescing limits.
    #[inline]
    #[must_use]
    pub const fn limits(&self) -> HistoryLimits {
        self.limits
    }

    /// Update limits and immediately evict oldest entries if the new cap is tighter.
    pub fn set_limits(&mut self, limits: HistoryLimits) {
        self.limits = limits;
        self.enforce_limits();
    }

    /// Number of available undo transactions.
    #[inline]
    #[must_use]
    pub const fn undo_len(&self) -> usize {
        self.cursor
    }

    /// Number of available redo transactions.
    #[inline]
    #[must_use]
    pub fn redo_len(&self) -> usize {
        self.entries.len().saturating_sub(self.cursor)
    }

    /// `true` when an undo transaction can be executed (outside an open group).
    #[inline]
    #[must_use]
    pub const fn can_undo(&self) -> bool {
        self.cursor > 0 && self.group_depth == 0
    }

    /// `true` when a redo transaction can be executed (outside an open group).
    #[inline]
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.cursor < self.entries.len() && self.group_depth == 0
    }

    /// Estimated heap memory footprint of all retained entries in bytes.
    #[inline]
    #[must_use]
    pub const fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// `true` when the history cursor matches the last [`Self::mark_saved`] point.
    #[inline]
    #[must_use]
    pub fn is_clean(&self) -> bool {
        match self.saved_pos {
            Some(saved) => saved == self.current_pos() && self.active_group.is_empty(),
            None => false,
        }
    }

    /// Compact observable summary for UI bindings (toolbar Undo/Redo buttons, dirty dots).
    #[inline]
    #[must_use]
    pub fn summary(&self) -> HistorySummary {
        HistorySummary {
            can_undo: self.can_undo(),
            can_redo: self.can_redo(),
            undo_len: self.undo_len(),
            redo_len: self.redo_len(),
            is_clean: self.is_clean(),
        }
    }

    /// Mark the current position as clean (saved) and seal the top entry so subsequent edits
    /// cannot merge across the saved boundary.
    ///
    /// Calling this mid-transaction (inside a non-empty [`Self::begin_group`] block) clears the
    /// save point because an uncommitted mid-group state is not an addressable undo/redo boundary.
    pub fn mark_saved(&mut self) {
        self.saved_pos = if self.active_group.is_empty() {
            Some(self.current_pos())
        } else {
            None
        };
        self.sealed = true;
    }

    /// Prevent the next pushed edit from coalescing into the current top undo entry
    /// (call on pointer-up, cursor jump, paste, or explicit checkpoint).
    #[inline]
    pub fn seal(&mut self) {
        self.sealed = true;
    }

    /// Clear all undo/redo entries and reset the clean save point.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.cursor = 0;
        self.base_pos = 0;
        self.saved_pos = Some(0);
        self.total_bytes = 0;
        self.sealed = true;
        self.group_depth = 0;
        self.active_group.clear();
        self.active_group_bytes = 0;
        self.active_group_ts = None;
    }

    /// Start an atomic transaction group (nestable). All edits recorded until the matching
    /// [`Self::end_group`] fold into a single undo/redo step.
    pub fn begin_group(&mut self) {
        self.group_depth = self.group_depth.saturating_add(1);
    }

    /// Commit the current transaction group when the outermost group closes.
    pub fn end_group(&mut self) {
        if self.group_depth == 0 {
            return;
        }
        self.group_depth -= 1;
        if self.group_depth > 0 {
            return;
        }
        let mut items = core::mem::take(&mut self.active_group);
        let bytes = core::mem::take(&mut self.active_group_bytes);
        let ts = self.active_group_ts.take();
        if items.is_empty() {
            return;
        }
        let payload = if items.len() == 1 {
            EntryPayload::Single(items.pop().unwrap())
        } else {
            EntryPayload::Group(items)
        };
        self.push_stored(StoredEntry {
            payload,
            bytes,
            timestamp_ms: ts,
        });
        // Atomic groups never coalesce with subsequent individual edits.
        self.sealed = true;
    }

    /// Record an already-applied edit with explicit byte size and optional coalescing callback.
    pub fn push_with_merge(
        &mut self,
        edit: E,
        edit_bytes: usize,
        timestamp_ms: Option<u64>,
        try_merge: impl FnOnce(&mut E, E) -> (MergeOutcome<E>, usize),
    ) {
        if self.group_depth > 0 {
            self.truncate_redo();
            self.active_group.push(edit);
            self.active_group_bytes = self.active_group_bytes.saturating_add(edit_bytes);
            self.active_group_ts = timestamp_ms;
            return;
        }

        // Attempt coalescing onto top unsealed single entry when no redo tail exists.
        let can_try_merge = !self.sealed
            && self.cursor > 0
            && self.cursor == self.entries.len()
            && self.saved_pos != Some(self.current_pos())
            && self
                .entries
                .back()
                .is_some_and(|top| matches!(top.payload, EntryPayload::Single(_)))
            && self.within_merge_window(timestamp_ms);

        if can_try_merge {
            let Some(top) = self.entries.back_mut() else {
                unreachable!();
            };
            let EntryPayload::Single(prev) = &mut top.payload else {
                unreachable!();
            };
            let (outcome, new_bytes) = try_merge(prev, edit);
            match outcome {
                MergeOutcome::Merged => {
                    self.total_bytes = self
                        .total_bytes
                        .saturating_sub(top.bytes)
                        .saturating_add(new_bytes);
                    top.bytes = new_bytes;
                    top.timestamp_ms = timestamp_ms;
                    self.enforce_limits();
                    return;
                }
                MergeOutcome::Cancelled => {
                    if let Some(removed) = self.entries.pop_back() {
                        self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
                        self.cursor -= 1;
                    }
                    self.sealed = true;
                    return;
                }
                MergeOutcome::Separate(separate) => {
                    self.push_stored(StoredEntry {
                        payload: EntryPayload::Single(separate),
                        bytes: edit_bytes,
                        timestamp_ms,
                    });
                    return;
                }
            }
        }

        self.push_stored(StoredEntry {
            payload: EntryPayload::Single(edit),
            bytes: edit_bytes,
            timestamp_ms,
        });
    }

    /// Record an already-applied edit without merging.
    pub fn push(&mut self, edit: E, edit_bytes: usize, timestamp_ms: Option<u64>) {
        self.push_with_merge(edit, edit_bytes, timestamp_ms, |_, next| {
            (MergeOutcome::Separate(next), 0)
        });
    }

    /// Execute undo via a custom closure called once per item in reverse order for groups.
    ///
    /// Returns `Ok(false)` if nothing to undo, `Ok(true)` if one transaction was undone, or
    /// `Err(err)` without advancing the cursor if `apply_undo` fails.
    pub fn undo_with<Err>(
        &mut self,
        mut apply_undo: impl FnMut(&mut E) -> Result<(), Err>,
    ) -> Result<bool, Err> {
        if !self.can_undo() {
            return Ok(false);
        }
        let target_idx = self.cursor - 1;
        let entry = &mut self.entries[target_idx];
        match &mut entry.payload {
            EntryPayload::Single(item) => {
                apply_undo(item)?;
            }
            EntryPayload::Group(items) => {
                for item in items.iter_mut().rev() {
                    apply_undo(item)?;
                }
            }
        }
        self.cursor -= 1;
        self.sealed = true;
        Ok(true)
    }

    /// Execute redo via a custom closure called once per item in forward order for groups.
    ///
    /// Returns `Ok(false)` if nothing to redo, `Ok(true)` if one transaction was redone, or
    /// `Err(err)` without advancing the cursor if `apply_redo` fails.
    pub fn redo_with<Err>(
        &mut self,
        mut apply_redo: impl FnMut(&mut E) -> Result<(), Err>,
    ) -> Result<bool, Err> {
        if !self.can_redo() {
            return Ok(false);
        }
        let entry = &mut self.entries[self.cursor];
        match &mut entry.payload {
            EntryPayload::Single(item) => {
                apply_redo(item)?;
            }
            EntryPayload::Group(items) => {
                for item in items.iter_mut() {
                    apply_redo(item)?;
                }
            }
        }
        self.cursor += 1;
        self.sealed = true;
        Ok(true)
    }

    /// Apply `edit` to `target` and record it into history (coalescing via [`Undoable::try_merge`]).
    pub fn apply<T: ?Sized>(
        &mut self,
        target: &mut T,
        mut edit: E,
        timestamp_ms: Option<u64>,
    ) -> Result<(), E::Error>
    where
        E: Undoable<T>,
    {
        edit.apply(target)?;
        let bytes = edit.memory_bytes();
        self.push_with_merge(edit, bytes, timestamp_ms, |prev, next| {
            let outcome = prev.try_merge(next);
            let updated_bytes = prev.memory_bytes();
            (outcome, updated_bytes)
        });
        Ok(())
    }

    /// Undo the top transaction against `target`. If a multi-item group fails partway through,
    /// already-undone items are re-applied best-effort and the cursor stays unchanged.
    pub fn undo<T: ?Sized>(&mut self, target: &mut T) -> Result<bool, E::Error>
    where
        E: Undoable<T>,
    {
        if !self.can_undo() {
            return Ok(false);
        }
        let target_idx = self.cursor - 1;
        let entry = &mut self.entries[target_idx];
        match &mut entry.payload {
            EntryPayload::Single(item) => {
                item.undo(target)?;
            }
            EntryPayload::Group(items) => {
                let len = items.len();
                for i in (0..len).rev() {
                    if let Err(err) = items[i].undo(target) {
                        for item in &mut items[(i + 1)..len] {
                            let _ = item.apply(target);
                        }
                        return Err(err);
                    }
                }
            }
        }
        self.cursor -= 1;
        self.sealed = true;
        Ok(true)
    }

    /// Redo the next transaction against `target`. If a multi-item group fails partway through,
    /// already-applied items are undone best-effort and the cursor stays unchanged.
    pub fn redo<T: ?Sized>(&mut self, target: &mut T) -> Result<bool, E::Error>
    where
        E: Undoable<T>,
    {
        if !self.can_redo() {
            return Ok(false);
        }
        let entry = &mut self.entries[self.cursor];
        match &mut entry.payload {
            EntryPayload::Single(item) => {
                item.apply(target)?;
            }
            EntryPayload::Group(items) => {
                for i in 0..items.len() {
                    if let Err(err) = items[i].apply(target) {
                        for item in items[..i].iter_mut().rev() {
                            let _ = item.undo(target);
                        }
                        return Err(err);
                    }
                }
            }
        }
        self.cursor += 1;
        self.sealed = true;
        Ok(true)
    }

    /// Execute a closure inside an atomic transaction group (nesting-safe).
    pub fn group<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.begin_group();
        let out = f(self);
        self.end_group();
        out
    }

    fn within_merge_window(&self, timestamp_ms: Option<u64>) -> bool {
        let Some(window) = self.limits.merge_window_ms else {
            return true;
        };
        match (
            self.entries.back().and_then(|top| top.timestamp_ms),
            timestamp_ms,
        ) {
            (Some(prev), Some(now)) => now >= prev && now.saturating_sub(prev) <= window,
            _ => true,
        }
    }

    fn truncate_redo(&mut self) {
        let cur = self.current_pos();
        if let Some(saved) = self.saved_pos
            && saved > cur
        {
            self.saved_pos = None;
        }
        while self.entries.len() > self.cursor {
            if let Some(removed) = self.entries.pop_back() {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
            }
        }
    }

    fn push_stored(&mut self, entry: StoredEntry<E>) {
        self.truncate_redo();
        self.total_bytes = self.total_bytes.saturating_add(entry.bytes);
        self.entries.push_back(entry);
        self.cursor = self.entries.len();
        self.sealed = false;
        self.enforce_limits();
    }

    fn enforce_limits(&mut self) {
        let over_entries = |this: &Self| {
            this.limits
                .max_entries
                .is_some_and(|max| this.entries.len() > max)
        };
        let over_bytes = |this: &Self| {
            this.limits
                .max_bytes
                .is_some_and(|max| this.total_bytes > max)
        };

        while !self.entries.is_empty() && (over_entries(self) || over_bytes(self)) {
            if self.cursor > 0 {
                if let Some(removed) = self.entries.pop_front() {
                    self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
                    self.cursor -= 1;
                    self.base_pos = self.base_pos.saturating_add(1);
                    if let Some(saved) = self.saved_pos
                        && saved < self.base_pos
                    {
                        self.saved_pos = None;
                    }
                }
            } else if let Some(removed) = self.entries.pop_back() {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
                if let Some(saved) = self.saved_pos
                    && saved > self.base_pos.saturating_add(self.entries.len() as u64)
                {
                    self.saved_pos = None;
                }
            }
        }
    }
}
