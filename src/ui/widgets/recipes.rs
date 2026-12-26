//! High-level cross-backend recipes built from core `mirui` primitives:
//! fuzzy [`PickerFilter`] (for `TextInput` + `LazyList` + `ListSelection`)
//! and [`ToastQueue`] / [`ToastTone`].
//!
//! All data structures are `no_std + alloc` compatible and reuse internal storage
//! to avoid steady-state heap allocations.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use crate::ui::theme::{ColorToken, ThemedColor};

// ---------------------------------------------------------------------------
// Picker: Fuzzy subsequence matcher & reusable filtered index buffer
// ---------------------------------------------------------------------------

/// Score a fuzzy subsequence match of `query` against `candidate` (ASCII case-insensitive).
///
/// Returns `Some(score)` where higher scores indicate better matches (prefix bonus,
/// word-boundary bonus after `/`, `\`, `_`, `-`, ` `, `.` or camelCase transitions,
/// and consecutive-run bonus), or `None` if `query` is not a subsequence of `candidate`.
/// Zero heap allocations.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let mut score = 0i32;
    let mut q_iter = query.chars().peekable();
    let mut consecutive_run = 0i32;
    let mut prev_sep = true;
    let mut prev_lower = false;
    let mut first_match_pos: Option<usize> = None;
    let mut cand_chars = 0usize;

    for (idx, c) in candidate.chars().enumerate() {
        cand_chars += 1;
        let is_camel_boundary = prev_lower && c.is_ascii_uppercase();
        let matched = match q_iter.peek() {
            Some(&qc) => c.eq_ignore_ascii_case(&qc),
            None => false,
        };
        if matched {
            q_iter.next();
            if first_match_pos.is_none() {
                first_match_pos = Some(idx);
            }
            score += 10;
            if consecutive_run > 0 {
                // Reward contiguous substrings smoothly while capping runaway growth.
                score += 15 + (consecutive_run.min(4) * 2);
            }
            if prev_sep || is_camel_boundary {
                score += 12; // word-boundary / prefix / camelCase bonus
            }
            if idx == 0 {
                score += 8; // exact start bonus
            }
            consecutive_run += 1;
        } else {
            consecutive_run = 0;
        }
        prev_sep = matches!(c, '/' | '\\' | '_' | '-' | ' ' | '.');
        prev_lower = c.is_ascii_lowercase();
    }

    if q_iter.peek().is_some() {
        return None;
    }
    // Slight preference for shorter candidates (in Unicode scalar chars, not UTF-8 bytes)
    // and earlier matches.
    let len_penalty = (cand_chars.min(512) as i32) / 4;
    let start_penalty = first_match_pos.unwrap_or(0).min(128) as i32;
    Some(score - len_penalty - start_penalty)
}

/// Reusable fuzzy-filtered index list designed to feed `LazyList (items: filter.len() as u32)`
/// + `ListSelection::single()` + `TextInput` in command palettes and file pickers.
#[derive(Clone, Debug, Default)]
pub struct PickerFilter {
    scored: Vec<(usize, i32)>,
}

impl PickerFilter {
    pub const fn new() -> Self {
        Self { scored: Vec::new() }
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self {
            scored: Vec::with_capacity(cap),
        }
    }

    /// Re-filter `candidates` against `query` reusing the internal buffer.
    pub fn filter<'a, I>(&mut self, query: &str, candidates: I)
    where
        I: IntoIterator<Item = &'a str>,
    {
        self.scored.clear();
        for (idx, text) in candidates.into_iter().enumerate() {
            if let Some(score) = fuzzy_score(query, text) {
                self.scored.push((idx, score));
            }
        }
        if !query.is_empty() {
            // Stable descending score sort, breaking ties by original index.
            self.scored
                .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.scored.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.scored.is_empty()
    }

    /// Map a visible row index in the picker's `LazyList` back to the original candidate index.
    #[inline]
    pub fn source_index(&self, visible_row: usize) -> Option<usize> {
        self.scored.get(visible_row).map(|&(idx, _)| idx)
    }

    pub fn matches(&self) -> &[(usize, i32)] {
        &self.scored
    }
}

// ---------------------------------------------------------------------------
// Toast: Timed notification queue with semantic tones
// ---------------------------------------------------------------------------

/// Semantic severity tone for transient [`ToastEntry`] notifications.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastTone {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

impl ToastTone {
    /// Theme color token suited for accents/borders on this tone.
    pub const fn accent_color(self) -> ThemedColor {
        match self {
            Self::Info => ThemedColor::Token(ColorToken::Primary),
            Self::Success => ThemedColor::Token(ColorToken::Success),
            Self::Warning => ThemedColor::Token(ColorToken::Tertiary),
            Self::Error => ThemedColor::Token(ColorToken::Error),
        }
    }

    /// Compact 1-cell status glyph for both TUI and GUI badges.
    pub const fn badge_icon(self) -> &'static str {
        match self {
            Self::Info => "i",
            Self::Success => "✓",
            Self::Warning => "!",
            Self::Error => "×",
        }
    }
}

/// One active toast entry managed by [`ToastQueue`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastEntry {
    pub id: u64,
    pub tone: ToastTone,
    pub message: Cow<'static, str>,
    pub expires_at_ms: u32,
}

/// Bounded transient toast notification queue driven by `MonoClock::now_ms()`.
#[derive(Clone, Debug)]
pub struct ToastQueue {
    entries: Vec<ToastEntry>,
    max_visible: usize,
    next_id: u64,
}

impl Default for ToastQueue {
    fn default() -> Self {
        Self::new(4)
    }
}

impl ToastQueue {
    pub fn new(max_visible: usize) -> Self {
        let cap = max_visible.max(1);
        Self {
            entries: Vec::with_capacity(cap),
            max_visible: cap,
            next_id: 1,
        }
    }

    /// Push a new toast expiring at `now_ms + ttl_ms`, evicting the oldest if full.
    pub fn push(
        &mut self,
        tone: ToastTone,
        message: impl Into<Cow<'static, str>>,
        now_ms: u32,
        ttl_ms: u32,
    ) -> u64 {
        if self.entries.len() >= self.max_visible {
            self.entries.remove(0);
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        // Cap TTL to `i32::MAX` so wrap-safe signed delta comparison stays unambiguous.
        let bounded_ttl = ttl_ms.min(i32::MAX as u32);
        self.entries.push(ToastEntry {
            id,
            tone,
            message: message.into(),
            expires_at_ms: now_ms.wrapping_add(bounded_ttl),
        });
        id
    }

    /// Dismiss a specific toast by id. Returns `true` if removed.
    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }

    /// Prune expired entries at `now_ms` using wrap-safe modular timestamp ordering.
    /// Returns `true` if any entry expired.
    pub fn expire(&mut self, now_ms: u32) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|e| (e.expires_at_ms.wrapping_sub(now_ms) as i32) > 0);
        self.entries.len() != before
    }

    #[inline]
    pub fn entries(&self) -> &[ToastEntry] {
        &self.entries
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
