//! Scoped multi-key chord recognizer state & value types (`g g`, `Space f f`, `Ctrl+K Ctrl+S`).
//!
//! Lives in `input::event` so UI widgets like [`HelpBar`](crate::ui::widgets::HelpBar) read
//! [`KeymapState`] without importing `app` plugins. Runtime event installation and
//! timeout expiry live in [`KeymapPlugin`](crate::app::plugins::KeymapPlugin).

use alloc::vec::Vec;

use crate::input::event::contract::{AppNotification, AppSource, Event};
use crate::input::event::input::{KEY_ESCAPE, Key, KeyModifiers, PhysicalKey};

/// Maximum keys in a single chord sequence (e.g. `Space f f` = 3).
pub const MAX_CHORD_KEYS: usize = 3;

/// One key press pattern matched by [`KeymapState`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyStroke {
    pub physical: Option<PhysicalKey>,
    pub code: u32,
    pub modifiers: KeyModifiers,
}

impl KeyStroke {
    pub const fn key(physical: PhysicalKey) -> Self {
        Self {
            physical: Some(physical),
            code: 0,
            modifiers: KeyModifiers {
                shift: false,
                control: false,
                alt: false,
                meta: false,
            },
        }
    }

    pub const fn char(ch: char) -> Self {
        Self {
            physical: None,
            code: ch as u32,
            modifiers: KeyModifiers {
                shift: false,
                control: false,
                alt: false,
                meta: false,
            },
        }
    }

    pub const fn ctrl(physical: PhysicalKey) -> Self {
        Self {
            physical: Some(physical),
            code: 0,
            modifiers: KeyModifiers {
                shift: false,
                control: true,
                alt: false,
                meta: false,
            },
        }
    }

    pub const fn alt(physical: PhysicalKey) -> Self {
        Self {
            physical: Some(physical),
            code: 0,
            modifiers: KeyModifiers {
                shift: false,
                control: false,
                alt: true,
                meta: false,
            },
        }
    }

    pub const fn shift(physical: PhysicalKey) -> Self {
        Self {
            physical: Some(physical),
            code: 0,
            modifiers: KeyModifiers {
                shift: true,
                control: false,
                alt: false,
                meta: false,
            },
        }
    }

    pub const fn meta(physical: PhysicalKey) -> Self {
        Self {
            physical: Some(physical),
            code: 0,
            modifiers: KeyModifiers {
                shift: false,
                control: false,
                alt: false,
                meta: true,
            },
        }
    }

    /// Platform primary command shortcut (`Meta+key` on macOS/iOS, `Ctrl+key` elsewhere).
    pub const fn primary(physical: PhysicalKey) -> Self {
        Self {
            physical: Some(physical),
            code: 0,
            modifiers: KeyModifiers::PRIMARY,
        }
    }

    pub const fn with_modifiers(mut self, modifiers: KeyModifiers) -> Self {
        self.modifiers = modifiers;
        self
    }

    /// Check whether an incoming [`Key`] event matches this stroke.
    ///
    /// Normalizes across physical-only and character-only key events so
    /// `KeyStroke::key(PhysicalKey::KeyG)` and `KeyStroke::char('g')` match
    /// consistently across terminal and desktop backends.
    pub fn matches(&self, key: &Key) -> bool {
        let mods = key.modifiers.unwrap_or_default();
        if mods.control != self.modifiers.control
            || mods.alt != self.modifiers.alt
            || mods.meta != self.modifiers.meta
        {
            return false;
        }
        if let Some(phys) = self.physical {
            if key.physical == Some(phys) && mods.shift == self.modifiers.shift {
                return true;
            }
            if key.physical.is_none() && key.code != 0 {
                if let Some(expected) = physical_key_char(phys, self.modifiers.shift) {
                    if key.code == expected as u32 {
                        return true;
                    }
                }
            }
        }
        if self.code != 0 {
            if key.code == self.code {
                return true;
            }
            if key.code == 0 {
                if let Some(phys) = key.physical {
                    if let Some(ch) = physical_key_char(phys, mods.shift) {
                        if ch as u32 == self.code {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// Format a short human-readable keycap (`"Ctrl+P"`, `"Space"`, `"g"`) into `out`.
    pub fn format_cap<'a>(&self, out: &'a mut [u8]) -> &'a str {
        let mut len = 0usize;
        let mut push = |s: &str| {
            let b = s.as_bytes();
            if len + b.len() <= out.len() {
                out[len..len + b.len()].copy_from_slice(b);
                len += b.len();
            }
        };
        if self.modifiers.control {
            push("Ctrl+");
        }
        if self.modifiers.alt {
            push("Alt+");
        }
        if self.modifiers.meta {
            push("Meta+");
        }
        if self.modifiers.shift && self.physical.is_some() {
            push("Shift+");
        }
        if let Some(phys) = self.physical {
            push(physical_key_cap(phys));
        } else if let Some(ch) = char::from_u32(self.code) {
            let mut tmp = [0u8; 4];
            push(ch.encode_utf8(&mut tmp));
        }
        core::str::from_utf8(&out[..len]).unwrap_or("")
    }
}

fn physical_key_char(key: PhysicalKey, shift: bool) -> Option<char> {
    let base = match key {
        PhysicalKey::Space => return Some(' '),
        PhysicalKey::KeyA => 'a',
        PhysicalKey::KeyB => 'b',
        PhysicalKey::KeyC => 'c',
        PhysicalKey::KeyD => 'd',
        PhysicalKey::KeyE => 'e',
        PhysicalKey::KeyF => 'f',
        PhysicalKey::KeyG => 'g',
        PhysicalKey::KeyH => 'h',
        PhysicalKey::KeyI => 'i',
        PhysicalKey::KeyJ => 'j',
        PhysicalKey::KeyK => 'k',
        PhysicalKey::KeyL => 'l',
        PhysicalKey::KeyM => 'm',
        PhysicalKey::KeyN => 'n',
        PhysicalKey::KeyO => 'o',
        PhysicalKey::KeyP => 'p',
        PhysicalKey::KeyQ => 'q',
        PhysicalKey::KeyR => 'r',
        PhysicalKey::KeyS => 's',
        PhysicalKey::KeyT => 't',
        PhysicalKey::KeyU => 'u',
        PhysicalKey::KeyV => 'v',
        PhysicalKey::KeyW => 'w',
        PhysicalKey::KeyX => 'x',
        PhysicalKey::KeyY => 'y',
        PhysicalKey::KeyZ => 'z',
        PhysicalKey::Digit0 => return Some(if shift { ')' } else { '0' }),
        PhysicalKey::Digit1 => return Some(if shift { '!' } else { '1' }),
        PhysicalKey::Digit2 => return Some(if shift { '@' } else { '2' }),
        PhysicalKey::Digit3 => return Some(if shift { '#' } else { '3' }),
        PhysicalKey::Digit4 => return Some(if shift { '$' } else { '4' }),
        PhysicalKey::Digit5 => return Some(if shift { '%' } else { '5' }),
        PhysicalKey::Digit6 => return Some(if shift { '^' } else { '6' }),
        PhysicalKey::Digit7 => return Some(if shift { '&' } else { '7' }),
        PhysicalKey::Digit8 => return Some(if shift { '*' } else { '8' }),
        PhysicalKey::Digit9 => return Some(if shift { '(' } else { '9' }),
        _ => return None,
    };
    Some(if shift {
        base.to_ascii_uppercase()
    } else {
        base
    })
}

fn physical_key_cap(key: PhysicalKey) -> &'static str {
    match key {
        PhysicalKey::Space => "Space",
        PhysicalKey::Enter => "Enter",
        PhysicalKey::Escape => "Esc",
        PhysicalKey::Tab => "Tab",
        PhysicalKey::Backspace => "Bksp",
        PhysicalKey::Delete => "Del",
        PhysicalKey::ArrowUp => "↑",
        PhysicalKey::ArrowDown => "↓",
        PhysicalKey::ArrowLeft => "←",
        PhysicalKey::ArrowRight => "→",
        PhysicalKey::Home => "Home",
        PhysicalKey::End => "End",
        PhysicalKey::PageUp => "PgUp",
        PhysicalKey::PageDown => "PgDn",
        PhysicalKey::KeyA => "a",
        PhysicalKey::KeyB => "b",
        PhysicalKey::KeyC => "c",
        PhysicalKey::KeyD => "d",
        PhysicalKey::KeyE => "e",
        PhysicalKey::KeyF => "f",
        PhysicalKey::KeyG => "g",
        PhysicalKey::KeyH => "h",
        PhysicalKey::KeyI => "i",
        PhysicalKey::KeyJ => "j",
        PhysicalKey::KeyK => "k",
        PhysicalKey::KeyL => "l",
        PhysicalKey::KeyM => "m",
        PhysicalKey::KeyN => "n",
        PhysicalKey::KeyO => "o",
        PhysicalKey::KeyP => "p",
        PhysicalKey::KeyQ => "q",
        PhysicalKey::KeyR => "r",
        PhysicalKey::KeyS => "s",
        PhysicalKey::KeyT => "t",
        PhysicalKey::KeyU => "u",
        PhysicalKey::KeyV => "v",
        PhysicalKey::KeyW => "w",
        PhysicalKey::KeyX => "x",
        PhysicalKey::KeyY => "y",
        PhysicalKey::KeyZ => "z",
        PhysicalKey::Digit0 => "0",
        PhysicalKey::Digit1 => "1",
        PhysicalKey::Digit2 => "2",
        PhysicalKey::Digit3 => "3",
        PhysicalKey::Digit4 => "4",
        PhysicalKey::Digit5 => "5",
        PhysicalKey::Digit6 => "6",
        PhysicalKey::Digit7 => "7",
        PhysicalKey::Digit8 => "8",
        PhysicalKey::Digit9 => "9",
        _ => "Key",
    }
}

/// Fixed-capacity chord sequence of 1 to 3 [`KeyStroke`]s (zero heap allocation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyChord {
    keys: [KeyStroke; MAX_CHORD_KEYS],
    len: u8,
}

impl KeyChord {
    pub const fn single(a: KeyStroke) -> Self {
        Self {
            keys: [a, a, a],
            len: 1,
        }
    }

    pub const fn pair(a: KeyStroke, b: KeyStroke) -> Self {
        Self {
            keys: [a, b, b],
            len: 2,
        }
    }

    pub const fn triple(a: KeyStroke, b: KeyStroke, c: KeyStroke) -> Self {
        Self {
            keys: [a, b, c],
            len: 3,
        }
    }

    #[inline]
    pub const fn first(&self) -> KeyStroke {
        self.keys[0]
    }

    #[inline]
    pub fn as_slice(&self) -> &[KeyStroke] {
        &self.keys[..usize::from(self.len)]
    }

    /// Format chord keys separated by spaces (e.g. `"g g"`, `"Space f f"`) into `out`.
    pub fn format_label<'a>(&self, out: &'a mut [u8]) -> &'a str {
        let mut len = 0usize;
        let mut cap_buf = [0u8; 24];
        for (idx, stroke) in self.as_slice().iter().enumerate() {
            if idx > 0 && len < out.len() {
                out[len] = b' ';
                len += 1;
            }
            let cap = stroke.format_cap(&mut cap_buf);
            let b = cap.as_bytes();
            if len + b.len() <= out.len() {
                out[len..len + b.len()].copy_from_slice(b);
                len += b.len();
            }
        }
        core::str::from_utf8(&out[..len]).unwrap_or("")
    }
}

const fn default_suppress_in_text_input(chord: KeyChord) -> bool {
    let first = chord.first();
    let mods = first.modifiers;
    if mods.control || mods.alt || mods.meta {
        return false;
    }
    match first.physical {
        Some(physical) => physical.is_text_entry(),
        None => {
            first.code >= 0x20 && first.code != 0x7F && (first.code < 0x80 || first.code > 0x9F)
        }
    }
}

/// One registered keymap entry binding a [`KeyChord`] in `scope` (`""` = global) to `action`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyBinding {
    pub chord: KeyChord,
    pub action: &'static str,
    pub label: &'static str,
    pub scope: &'static str,
    /// When `true`, this binding yields while a `TextEditing` widget holds keyboard focus.
    /// Defaults to `true` for unmodified text-entry keys (letters, digits, punctuation, space)
    /// and `false` for modifier chords or non-text control keys (`Escape`, `Enter`, `F1..F24`).
    pub suppress_in_text_input: bool,
}

impl KeyBinding {
    pub const fn global(chord: KeyChord, action: &'static str, label: &'static str) -> Self {
        Self {
            chord,
            action,
            label,
            scope: "",
            suppress_in_text_input: default_suppress_in_text_input(chord),
        }
    }

    pub const fn scoped(
        scope: &'static str,
        chord: KeyChord,
        action: &'static str,
        label: &'static str,
    ) -> Self {
        Self {
            chord,
            action,
            label,
            scope,
            suppress_in_text_input: default_suppress_in_text_input(chord),
        }
    }

    /// Override whether this binding is suppressed while a `TextEditing` widget is focused.
    pub const fn with_suppress_in_text_input(mut self, suppress: bool) -> Self {
        self.suppress_in_text_input = suppress;
        self
    }
}

/// App-level notification emitted whenever [`KeymapState`] completes a chord binding.
#[mirui::native(opaque, event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeymapTriggered {
    pub action: &'static str,
    pub scope: &'static str,
}

impl Event for KeymapTriggered {
    type Route = AppNotification;
    type Source = AppSource;
    type Options = ();
}

/// Live chord state and active binding table stored as a `World` resource.
///
/// Read directly by [`HelpBar`](crate::ui::widgets::HelpBar) to display context-sensitive
/// key hints (and narrows automatically to matching suffixes while mid-chord).
#[derive(Clone, Debug)]
pub struct KeymapState {
    bindings: Vec<KeyBinding>,
    active_scope: &'static str,
    pending: [KeyStroke; MAX_CHORD_KEYS],
    pending_len: u8,
    pending_exact: Option<KeyBinding>,
    pending_since_ms: u32,
    timeout_ms: u32,
    revision: u64,
    text_input_focused: bool,
}

impl Default for KeymapState {
    fn default() -> Self {
        Self::new()
    }
}

impl KeymapState {
    pub const fn new() -> Self {
        let blank = KeyStroke::char('\0');
        Self {
            bindings: Vec::new(),
            active_scope: "",
            pending: [blank; MAX_CHORD_KEYS],
            pending_len: 0,
            pending_exact: None,
            pending_since_ms: 0,
            timeout_ms: 1000,
            revision: 0,
            text_input_focused: false,
        }
    }

    /// Whether a `TextEditing` widget currently holds focus as observed by [`KeymapPlugin`].
    #[inline]
    pub const fn text_input_focused(&self) -> bool {
        self.text_input_focused
    }

    /// Update the cached text-input focus state used for shortcut arbitration.
    #[inline]
    pub const fn set_text_input_focused(&mut self, focused: bool) {
        self.text_input_focused = focused;
    }

    pub fn set_scope(&mut self, scope: &'static str) {
        if self.active_scope != scope {
            self.active_scope = scope;
            self.pending_len = 0;
            self.pending_exact = None;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub const fn set_timeout_ms(&mut self, timeout_ms: u32) {
        self.timeout_ms = timeout_ms;
    }

    #[inline]
    pub const fn active_scope(&self) -> &'static str {
        self.active_scope
    }

    #[inline]
    pub fn pending(&self) -> &[KeyStroke] {
        &self.pending[..usize::from(self.pending_len)]
    }

    #[inline]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub fn add_binding(&mut self, binding: KeyBinding) {
        self.bindings.push(binding);
        self.revision = self.revision.wrapping_add(1);
    }

    /// Iterate bindings active in the current scope (global + `active_scope`), filtered by
    /// any currently buffered chord prefix so `HelpBar` acts as a live which-key popup.
    pub fn active_bindings(&self) -> impl Iterator<Item = &KeyBinding> {
        let scope = self.active_scope;
        let pending = self.pending();
        self.bindings.iter().filter(move |b| {
            let scope_ok = b.scope.is_empty() || b.scope == scope;
            if !scope_ok {
                return false;
            }
            if pending.is_empty() {
                return true;
            }
            let seq = b.chord.as_slice();
            seq.len() >= pending.len() && &seq[..pending.len()] == pending
        })
    }

    fn clear_pending(&mut self) {
        if self.pending_len > 0 || self.pending_exact.is_some() {
            self.pending_len = 0;
            self.pending_exact = None;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Expire an active pending chord prefix if `timeout_ms` has elapsed at `now_ms`.
    ///
    /// If an exact binding was shadowed by a longer chord sharing the same prefix,
    /// expiring the timeout commits and returns that deferred exact binding.
    pub fn expire_pending(&mut self, now_ms: u32) -> Option<KeymapTriggered> {
        if self.pending_len == 0 || self.timeout_ms == 0 {
            return None;
        }
        if now_ms.wrapping_sub(self.pending_since_ms) > self.timeout_ms {
            let deferred = self.pending_exact.take();
            self.clear_pending();
            return deferred.map(|b| KeymapTriggered {
                action: b.action,
                scope: b.scope,
            });
        }
        None
    }

    /// Feed a pressed [`Key`] at `now_ms`. Returns `(consumed, Option<KeymapTriggered>)`.
    ///
    /// When an exact binding was shadowed by a longer prefix and a non-matching continuation
    /// key arrives, this commits the deferred exact binding; use [`Self::process_key_all`]
    /// when callers also want to observe a second binding triggered by the continuation key.
    pub fn process_key(&mut self, key: &Key, now_ms: u32) -> (bool, Option<KeymapTriggered>) {
        self.process_key_with_text_input(key, now_ms, false)
    }

    /// Feed a pressed [`Key`] at `now_ms`, suppressing bindings with
    /// [`KeyBinding::suppress_in_text_input`] when `in_text_input` is `true`.
    pub fn process_key_with_text_input(
        &mut self,
        key: &Key,
        now_ms: u32,
        in_text_input: bool,
    ) -> (bool, Option<KeymapTriggered>) {
        let (consumed, events) = self.process_key_all_with_text_input(key, now_ms, in_text_input);
        (consumed, events[0].or(events[1]))
    }

    /// Feed a pressed [`Key`] at `now_ms`, returning `(consumed, [first_trigger, second_trigger])`.
    ///
    /// Up to two triggers can fire in a single step: a deferred prefix-shadowed exact binding
    /// flushed on timeout or mismatch, followed by a binding triggered by `key` itself.
    pub fn process_key_all(
        &mut self,
        key: &Key,
        now_ms: u32,
    ) -> (bool, [Option<KeymapTriggered>; 2]) {
        self.process_key_all_with_text_input(key, now_ms, false)
    }

    /// Feed a pressed [`Key`] at `now_ms` with text-input focus arbitration, returning
    /// `(consumed, [first_trigger, second_trigger])`.
    pub fn process_key_all_with_text_input(
        &mut self,
        key: &Key,
        now_ms: u32,
        in_text_input: bool,
    ) -> (bool, [Option<KeymapTriggered>; 2]) {
        self.text_input_focused = in_text_input;
        if !key.pressed {
            return (false, [None, None]);
        }

        let first = self.expire_pending(now_ms);

        // Escape cancels an active chord prefix cleanly without firing any deferred exact match.
        if self.pending_len > 0
            && (key.physical == Some(PhysicalKey::Escape) || key.code == KEY_ESCAPE)
        {
            self.clear_pending();
            return (true, [first, None]);
        }

        if in_text_input && self.pending_len > 0 && !self.has_pending_non_suppressed_binding() {
            self.clear_pending();
        }

        let (consumed, second) = self.step_key(key, now_ms, in_text_input);
        if consumed {
            if let Some(ev) = second {
                if first.is_none() {
                    return (true, [Some(ev), None]);
                }
                return (true, [first, Some(ev)]);
            }
            return (true, [first, None]);
        }

        if self.pending_len > 0 {
            // Unmatched continuation while a prefix was active: if the prefix itself
            // matched an exact binding, fire that exact binding and re-evaluate `key`
            // from the root state; otherwise cancel the prefix and consume the stray key.
            if let Some(deferred) = self.pending_exact.take() {
                self.clear_pending();
                let deferred_ev = KeymapTriggered {
                    action: deferred.action,
                    scope: deferred.scope,
                };
                let (re_consumed, re_ev) = self.step_key(key, now_ms, in_text_input);
                if first.is_none() {
                    return (re_consumed, [Some(deferred_ev), re_ev]);
                }
                return (re_consumed, [first, Some(deferred_ev)]);
            }
            self.clear_pending();
            return (true, [first, None]);
        }

        (false, [first, None])
    }

    fn has_pending_non_suppressed_binding(&self) -> bool {
        let scope = self.active_scope;
        let cur_len = usize::from(self.pending_len);
        self.bindings.iter().any(|b| {
            !b.suppress_in_text_input
                && (b.scope.is_empty() || b.scope == scope)
                && b.chord.as_slice().len() > cur_len
                && b.chord.as_slice()[..cur_len] == self.pending[..cur_len]
        })
    }

    fn step_key(
        &mut self,
        key: &Key,
        now_ms: u32,
        in_text_input: bool,
    ) -> (bool, Option<KeymapTriggered>) {
        let scope = self.active_scope;
        let cur_len = usize::from(self.pending_len);

        let mut exact_match: Option<KeyBinding> = None;
        let mut has_longer_prefix = false;
        let mut matched_stroke: Option<KeyStroke> = None;

        for &binding in &self.bindings {
            if in_text_input && binding.suppress_in_text_input {
                continue;
            }
            if !binding.scope.is_empty() && binding.scope != scope {
                continue;
            }
            let seq = binding.chord.as_slice();
            if seq.len() <= cur_len {
                continue;
            }
            if seq[..cur_len] != self.pending[..cur_len] {
                continue;
            }
            if !seq[cur_len].matches(key) {
                continue;
            }
            matched_stroke = Some(seq[cur_len]);
            if seq.len() == cur_len + 1 {
                // Scoped binding wins over global binding on exact collision.
                if exact_match.is_none() || !binding.scope.is_empty() {
                    exact_match = Some(binding);
                }
            } else {
                has_longer_prefix = true;
            }
        }

        if let Some(binding) = exact_match {
            if !has_longer_prefix {
                self.clear_pending();
                return (
                    true,
                    Some(KeymapTriggered {
                        action: binding.action,
                        scope: binding.scope,
                    }),
                );
            }
        }

        if let Some(stroke) = matched_stroke {
            if has_longer_prefix && cur_len < MAX_CHORD_KEYS {
                self.pending[cur_len] = stroke;
                self.pending_len = (cur_len + 1) as u8;
                self.pending_exact = exact_match;
                self.pending_since_ms = now_ms;
                self.revision = self.revision.wrapping_add(1);
                return (true, None);
            }
        }

        (false, None)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/keymap.rs"]
mod tests;
