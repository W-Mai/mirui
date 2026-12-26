//! Dual-track crossterm input translator with 1-slot `peeked` lookahead and
//! context-aware grapheme/IME burst coalescing.

use alloc::collections::VecDeque;
use alloc::string::String;
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers as CtModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use textflow::unicode::is_grapheme_boundary;

use crate::input::event::input::{
    InputEvent, KEY_A, KEY_BACKSPACE, KEY_C, KEY_DELETE, KEY_END, KEY_ESCAPE, KEY_HOME, KEY_LEFT,
    KEY_RETURN, KEY_RIGHT, KEY_TAB, KEY_UNKNOWN, KEY_V, KEY_X, KeyModifiers, PhysicalKey,
    PointerButton, PointerKind, TextCommitted, WHEEL_LINE_PIXELS,
};
use crate::types::Fixed;

use super::CellMetrics;

/// Abstract non-blocking feed of crossterm events (backed by `crossterm::event::poll(ZERO)`
/// in live terminals or a `VecDeque<Event>` in deterministic tests).
pub(crate) trait ImmediateEventFeed {
    fn poll_immediate(&mut self) -> Option<Event>;
}

/// Live crossterm zero-timeout poll feed.
pub(crate) struct LiveCrosstermFeed;

impl ImmediateEventFeed for LiveCrosstermFeed {
    fn poll_immediate(&mut self) -> Option<Event> {
        if crossterm::event::poll(core::time::Duration::ZERO).unwrap_or(false) {
            crossterm::event::read().ok()
        } else {
            None
        }
    }
}

/// Maximum consecutive mouse wheel / move / drag events folded into one coalesced
/// `InputEvent` so trackpad flings never flood layout/hit-test or starve rendering.
const MAX_COALESCED_MOUSE_EVENTS: usize = 64;

/// Stateful crossterm -> `mirui::InputEvent` translator retaining its burst buffer and
/// 1-slot lookahead across frames (0 steady-state allocations on ASCII keys).
pub(crate) struct CrosstermInputTranslator {
    metrics: CellMetrics,
    ctrl_c_quits: bool,
    row_origin: u16,
    inline_rows: Option<u16>,
    peeked: Option<Event>,
    burst_buf: String,
    outbox: VecDeque<InputEvent>,
    pending_resize: Option<(u16, u16)>,
}

impl CrosstermInputTranslator {
    pub(crate) fn new(metrics: CellMetrics, ctrl_c_quits: bool, row_origin: u16) -> Self {
        Self {
            metrics,
            ctrl_c_quits,
            row_origin,
            inline_rows: None,
            peeked: None,
            burst_buf: String::with_capacity(256),
            outbox: VecDeque::with_capacity(8),
            pending_resize: None,
        }
    }

    pub(crate) fn set_row_origin(&mut self, row_origin: u16) {
        self.row_origin = row_origin;
    }

    pub(crate) fn set_inline_region(&mut self, row_origin: u16, rows: Option<u16>) {
        self.row_origin = row_origin;
        self.inline_rows = rows;
    }

    #[inline]
    pub(crate) fn pop_outbox(&mut self) -> Option<InputEvent> {
        self.outbox.pop_front()
    }

    #[inline]
    pub(crate) fn take_resize(&mut self) -> Option<(u16, u16)> {
        self.pending_resize.take()
    }

    /// Take the next already-buffered event (`peeked` first, else from `feed`).
    fn next_raw(&mut self, feed: &mut impl ImmediateEventFeed) -> Option<Event> {
        self.peeked.take().or_else(|| feed.poll_immediate())
    }

    /// Peek the next immediately available event without consuming it.
    fn peek_raw(&mut self, feed: &mut impl ImmediateEventFeed) -> Option<&Event> {
        if self.peeked.is_none() {
            self.peeked = feed.poll_immediate();
        }
        self.peeked.as_ref()
    }

    /// Feed one already-read crossterm [`Event`] into the translator, using `feed` to
    /// coalesce any immediately-following grapheme-extending or non-ASCII characters.
    pub(crate) fn push_event(&mut self, event: Event, feed: &mut impl ImmediateEventFeed) {
        match event {
            Event::Key(key) => self.translate_key(key, feed),
            Event::Paste(raw) => {
                if !raw.is_empty() {
                    let text = if raw.contains('\r') {
                        normalize_paste(&raw)
                    } else {
                        raw
                    };
                    self.outbox
                        .push_back(InputEvent::TextCommitted(TextCommitted::new(text)));
                }
            }
            Event::Mouse(mouse) => self.translate_mouse(mouse, feed),
            Event::Resize(cols, rows) => {
                self.pending_resize = Some((cols, rows));
            }
            Event::FocusGained => {
                self.outbox
                    .push_back(InputEvent::HostFocus { focused: true });
            }
            Event::FocusLost => {
                self.outbox
                    .push_back(InputEvent::HostFocus { focused: false });
            }
        }
    }

    /// Drain either the next queued `InputEvent` or read & translate immediate events from `feed`.
    pub(crate) fn poll_from(&mut self, feed: &mut impl ImmediateEventFeed) -> Option<InputEvent> {
        const MAX_RAW_EVENTS_PER_POLL: usize = 64;
        if let Some(ev) = self.outbox.pop_front() {
            return Some(ev);
        }
        let mut raw_consumed = 0usize;
        while raw_consumed < MAX_RAW_EVENTS_PER_POLL
            && let Some(raw) = self.next_raw(feed)
        {
            raw_consumed += 1;
            self.push_event(raw, feed);
            if let Some(ev) = self.outbox.pop_front() {
                return Some(ev);
            }
        }
        None
    }

    fn translate_key(&mut self, key: KeyEvent, feed: &mut impl ImmediateEventFeed) {
        let mods = map_modifiers(key.modifiers);
        let pressed = !matches!(key.kind, KeyEventKind::Release);
        let repeat = matches!(key.kind, KeyEventKind::Repeat);

        // Ctrl+C quit handling when enabled.
        if self.ctrl_c_quits
            && pressed
            && mods.control
            && !mods.alt
            && !mods.meta
            && matches!(key.code, KeyCode::Char('c' | 'C'))
        {
            self.outbox.push_back(InputEvent::Quit);
            return;
        }

        // Plain printable character press/repeat (no Ctrl/Alt/Meta):
        // Context-aware coalescing preserving fast SSH Vim ASCII chords while keeping
        // CJK IME bursts and multi-codepoint Emoji / combining sequences atomic!
        if pressed && !mods.control && !mods.alt && !mods.meta {
            if let KeyCode::Char(ch) = key.code {
                if !ch.is_control() {
                    if ch.is_ascii() {
                        // Check if the immediately-following event extends this ASCII base into a
                        // multi-codepoint grapheme cluster (e.g. `1` + `\u{FE0F}` + `\u{20E3}`, `e` + `\u{0301}`).
                        let extends_grapheme = self
                            .peek_raw(feed)
                            .and_then(plain_char_press)
                            .is_some_and(|next_ch| {
                                self.burst_buf.clear();
                                self.burst_buf.push(ch);
                                let split = self.burst_buf.len();
                                self.burst_buf.push(next_ch);
                                !is_grapheme_boundary(&self.burst_buf, split)
                            });

                        if !extends_grapheme {
                            // Dual-track per-key ASCII: emits Key (for KeyboardState / shortcuts / Vim chords)
                            // followed by TextCommitted (for TextEditing).
                            self.outbox.push_back(InputEvent::Key {
                                code: u32::from(ch),
                                physical: map_ascii_physical(ch),
                                pressed: true,
                                modifiers: Some(mods),
                                repeat: Some(repeat),
                            });
                            // Zero-alloc `&'static str` slice for printable ASCII keystrokes!
                            self.outbox
                                .push_back(InputEvent::TextCommitted(TextCommitted::new(
                                    ascii_static_str(ch as u8),
                                )));
                            return;
                        }
                    }

                    // Non-ASCII or grapheme-extending sequence: coalesce immediately-queued
                    // unmodified printable char presses (bounded per burst) into ONE atomic
                    // TextCommitted, preserving any trailing shortcut (e.g. Ctrl+S) in `self.peeked`.
                    const MAX_BURST_CHARS: usize = 256;
                    self.burst_buf.clear();
                    self.burst_buf.push(ch);
                    let mut burst_chars = 1usize;
                    while burst_chars < MAX_BURST_CHARS
                        && let Some(next_ch) = self.peek_raw(feed).and_then(plain_char_press)
                    {
                        let _ = self.peeked.take();
                        self.burst_buf.push(next_ch);
                        burst_chars += 1;
                    }
                    self.outbox
                        .push_back(InputEvent::TextCommitted(TextCommitted::new(
                            self.burst_buf.clone(),
                        )));
                    return;
                }
            }
        }

        // All non-character keys, modifier combos, and key releases emit `InputEvent::Key`.
        let (code, physical, adjusted_mods) = map_key_code(key.code, mods);
        self.outbox.push_back(InputEvent::Key {
            code,
            physical,
            pressed,
            modifiers: Some(adjusted_mods),
            repeat: Some(repeat),
        });
    }

    #[inline]
    fn mouse_point(&self, mouse: &MouseEvent) -> Option<(Fixed, Fixed)> {
        if mouse.row < self.row_origin {
            return None;
        }
        let local_row = mouse.row - self.row_origin;
        if let Some(limit) = self.inline_rows {
            if local_row >= limit {
                return None;
            }
        }
        let cw = i32::from(self.metrics.cell_width_px());
        let ch = i32::from(self.metrics.cell_height_px());
        Some((
            Fixed::from_int(i32::from(mouse.column) * cw),
            Fixed::from_int(i32::from(local_row) * ch),
        ))
    }

    #[inline]
    fn wheel_delta(metrics: CellMetrics, kind: MouseEventKind) -> Option<(Fixed, Fixed)> {
        let step = if metrics == CellMetrics::Native {
            Fixed::ONE
        } else {
            WHEEL_LINE_PIXELS
        };
        match kind {
            MouseEventKind::ScrollUp => Some((Fixed::ZERO, step)),
            MouseEventKind::ScrollDown => Some((Fixed::ZERO, -step)),
            MouseEventKind::ScrollLeft => Some((-step, Fixed::ZERO)),
            MouseEventKind::ScrollRight => Some((step, Fixed::ZERO)),
            _ => None,
        }
    }

    fn translate_mouse(&mut self, mouse: MouseEvent, feed: &mut impl ImmediateEventFeed) {
        let Some((mut x, mut y)) = self.mouse_point(&mouse) else {
            return;
        };
        let metrics = self.metrics;

        if let Some((mut dx, mut dy)) = Self::wheel_delta(metrics, mouse.kind) {
            let mut last_col = mouse.column;
            let mut last_row = mouse.row;
            let mut coalesced = 1usize;
            while coalesced < MAX_COALESCED_MOUSE_EVENTS {
                match self.peek_raw(feed) {
                    Some(Event::Mouse(next)) if Self::wheel_delta(metrics, next.kind).is_some() => {
                        let next = *next;
                        let _ = self.peeked.take();
                        coalesced += 1;
                        if let Some((nx, ny)) = self.mouse_point(&next) {
                            let (ndx, ndy) = Self::wheel_delta(metrics, next.kind).unwrap();
                            dx += ndx;
                            dy += ndy;
                            x = nx;
                            y = ny;
                            last_col = next.column;
                            last_row = next.row;
                        }
                    }
                    // Skip redundant same-cell hover noise interleaved during trackpad flings.
                    Some(Event::Mouse(next))
                        if matches!(next.kind, MouseEventKind::Moved)
                            && next.column == last_col
                            && next.row == last_row =>
                    {
                        let _ = self.peeked.take();
                        coalesced += 1;
                    }
                    _ => break,
                }
            }
            if dx != Fixed::ZERO || dy != Fixed::ZERO {
                self.outbox.push_back(InputEvent::Wheel { dx, dy, x, y });
            }
            return;
        }

        if matches!(mouse.kind, MouseEventKind::Moved) {
            let mut coalesced = 1usize;
            while coalesced < MAX_COALESCED_MOUSE_EVENTS {
                match self.peek_raw(feed) {
                    Some(Event::Mouse(next)) if matches!(next.kind, MouseEventKind::Moved) => {
                        let next = *next;
                        let _ = self.peeked.take();
                        coalesced += 1;
                        if let Some((nx, ny)) = self.mouse_point(&next) {
                            x = nx;
                            y = ny;
                        }
                    }
                    _ => break,
                }
            }
            self.outbox.push_back(InputEvent::PointerMove {
                kind: PointerKind::Mouse,
                id: 0,
                x,
                y,
            });
            return;
        }

        if let MouseEventKind::Drag(btn) = mouse.kind {
            let mut coalesced = 1usize;
            while coalesced < MAX_COALESCED_MOUSE_EVENTS {
                match self.peek_raw(feed) {
                    Some(Event::Mouse(next)) if next.kind == MouseEventKind::Drag(btn) => {
                        let next = *next;
                        let _ = self.peeked.take();
                        coalesced += 1;
                        if let Some((nx, ny)) = self.mouse_point(&next) {
                            x = nx;
                            y = ny;
                        }
                    }
                    _ => break,
                }
            }
            self.outbox.push_back(InputEvent::PointerMove {
                kind: PointerKind::Mouse,
                id: 0,
                x,
                y,
            });
            return;
        }

        let ev = match mouse.kind {
            MouseEventKind::Down(btn) => InputEvent::PointerDown {
                kind: PointerKind::Mouse,
                id: 0,
                button: map_mouse_button(btn),
                x,
                y,
            },
            MouseEventKind::Up(btn) => InputEvent::PointerUp {
                kind: PointerKind::Mouse,
                id: 0,
                button: map_mouse_button(btn),
                x,
                y,
            },
            _ => return,
        };
        self.outbox.push_back(ev);
    }
}

#[inline]
fn plain_char_press(event: &Event) -> Option<char> {
    let Event::Key(k) = event else {
        return None;
    };
    if matches!(k.kind, KeyEventKind::Release) {
        return None;
    }
    if k.modifiers.intersects(
        CtModifiers::CONTROL | CtModifiers::ALT | CtModifiers::SUPER | CtModifiers::META,
    ) {
        return None;
    }
    match k.code {
        KeyCode::Char(c) if !c.is_control() => Some(c),
        _ => None,
    }
}

#[inline]
fn map_modifiers(mods: CtModifiers) -> KeyModifiers {
    KeyModifiers {
        shift: mods.contains(CtModifiers::SHIFT),
        control: mods.contains(CtModifiers::CONTROL),
        alt: mods.contains(CtModifiers::ALT),
        meta: mods.intersects(CtModifiers::SUPER | CtModifiers::META),
    }
}

#[inline]
fn map_mouse_button(btn: MouseButton) -> PointerButton {
    match btn {
        MouseButton::Left => PointerButton::Primary,
        MouseButton::Right => PointerButton::Secondary,
        MouseButton::Middle => PointerButton::Middle,
    }
}

fn map_key_code(code: KeyCode, mut mods: KeyModifiers) -> (u32, Option<PhysicalKey>, KeyModifiers) {
    match code {
        KeyCode::Backspace => (KEY_BACKSPACE, Some(PhysicalKey::Backspace), mods),
        KeyCode::Enter => (KEY_RETURN, Some(PhysicalKey::Enter), mods),
        KeyCode::Left => (KEY_LEFT, Some(PhysicalKey::ArrowLeft), mods),
        KeyCode::Right => (KEY_RIGHT, Some(PhysicalKey::ArrowRight), mods),
        KeyCode::Up => (KEY_UNKNOWN, Some(PhysicalKey::ArrowUp), mods),
        KeyCode::Down => (KEY_UNKNOWN, Some(PhysicalKey::ArrowDown), mods),
        KeyCode::Home => (KEY_HOME, Some(PhysicalKey::Home), mods),
        KeyCode::End => (KEY_END, Some(PhysicalKey::End), mods),
        KeyCode::PageUp => (KEY_UNKNOWN, Some(PhysicalKey::PageUp), mods),
        KeyCode::PageDown => (KEY_UNKNOWN, Some(PhysicalKey::PageDown), mods),
        KeyCode::Tab => (KEY_TAB, Some(PhysicalKey::Tab), mods),
        KeyCode::BackTab => {
            mods.shift = true;
            (KEY_TAB, Some(PhysicalKey::Tab), mods)
        }
        KeyCode::Delete => (KEY_DELETE, Some(PhysicalKey::Delete), mods),
        KeyCode::Insert => (KEY_UNKNOWN, Some(PhysicalKey::Insert), mods),
        KeyCode::Esc => (KEY_ESCAPE, Some(PhysicalKey::Escape), mods),
        KeyCode::Null => {
            mods.control = true;
            (u32::from(' '), Some(PhysicalKey::Space), mods)
        }
        KeyCode::F(n) => (KEY_UNKNOWN, map_f_key(n), mods),
        KeyCode::Char(ch) => {
            let logical = if mods.control || mods.meta {
                match ch.to_ascii_lowercase() {
                    'a' => KEY_A,
                    'c' => KEY_C,
                    'v' => KEY_V,
                    'x' => KEY_X,
                    other => u32::from(other),
                }
            } else {
                u32::from(ch)
            };
            (logical, map_ascii_physical(ch), mods)
        }
        _ => (KEY_UNKNOWN, None, mods),
    }
}

fn map_f_key(n: u8) -> Option<PhysicalKey> {
    Some(match n {
        1 => PhysicalKey::F1,
        2 => PhysicalKey::F2,
        3 => PhysicalKey::F3,
        4 => PhysicalKey::F4,
        5 => PhysicalKey::F5,
        6 => PhysicalKey::F6,
        7 => PhysicalKey::F7,
        8 => PhysicalKey::F8,
        9 => PhysicalKey::F9,
        10 => PhysicalKey::F10,
        11 => PhysicalKey::F11,
        12 => PhysicalKey::F12,
        _ => return None,
    })
}

fn map_ascii_physical(ch: char) -> Option<PhysicalKey> {
    Some(match ch.to_ascii_lowercase() {
        ' ' => PhysicalKey::Space,
        'a' => PhysicalKey::KeyA,
        'b' => PhysicalKey::KeyB,
        'c' => PhysicalKey::KeyC,
        'd' => PhysicalKey::KeyD,
        'e' => PhysicalKey::KeyE,
        'f' => PhysicalKey::KeyF,
        'g' => PhysicalKey::KeyG,
        'h' => PhysicalKey::KeyH,
        'i' => PhysicalKey::KeyI,
        'j' => PhysicalKey::KeyJ,
        'k' => PhysicalKey::KeyK,
        'l' => PhysicalKey::KeyL,
        'm' => PhysicalKey::KeyM,
        'n' => PhysicalKey::KeyN,
        'o' => PhysicalKey::KeyO,
        'p' => PhysicalKey::KeyP,
        'q' => PhysicalKey::KeyQ,
        'r' => PhysicalKey::KeyR,
        's' => PhysicalKey::KeyS,
        't' => PhysicalKey::KeyT,
        'u' => PhysicalKey::KeyU,
        'v' => PhysicalKey::KeyV,
        'w' => PhysicalKey::KeyW,
        'x' => PhysicalKey::KeyX,
        'y' => PhysicalKey::KeyY,
        'z' => PhysicalKey::KeyZ,
        '0' | ')' => PhysicalKey::Digit0,
        '1' | '!' => PhysicalKey::Digit1,
        '2' | '@' => PhysicalKey::Digit2,
        '3' | '#' => PhysicalKey::Digit3,
        '4' | '$' => PhysicalKey::Digit4,
        '5' | '%' => PhysicalKey::Digit5,
        '6' | '^' => PhysicalKey::Digit6,
        '7' | '&' => PhysicalKey::Digit7,
        '8' | '*' => PhysicalKey::Digit8,
        '9' | '(' => PhysicalKey::Digit9,
        '-' | '_' => PhysicalKey::Minus,
        '=' | '+' => PhysicalKey::Equal,
        '[' | '{' => PhysicalKey::BracketLeft,
        ']' | '}' => PhysicalKey::BracketRight,
        '\\' | '|' => PhysicalKey::Backslash,
        ';' | ':' => PhysicalKey::Semicolon,
        '\'' | '"' => PhysicalKey::Quote,
        '`' | '~' => PhysicalKey::Backquote,
        ',' | '<' => PhysicalKey::Comma,
        '.' | '>' => PhysicalKey::Period,
        '/' | '?' => PhysicalKey::Slash,
        _ => return None,
    })
}

fn ascii_static_str(byte: u8) -> &'static str {
    const TABLE: &str = "\x00\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\x0c\x0d\x0e\x0f\
\x10\x11\x12\x13\x14\x15\x16\x17\x18\x19\x1a\x1b\x1c\x1d\x1e\x1f\
\x20!\"#$%&'()*+,-./0123456789:;<=>?\
@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_\
`abcdefghijklmnopqrstuvwxyz{|}~\x7f";
    let idx = usize::from(byte & 0x7f);
    &TABLE[idx..idx + 1]
}

fn normalize_paste(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
#[path = "../../../tests/unit/surface/tui/crossterm_input.rs"]
mod tests;
