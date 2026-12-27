//! Pure Rust VT100 / ANSI / CSI / SS3 / Bracketed-Paste / SGR-1006 mouse input decoder
//! translating raw terminal input streams (e.g. `xterm.js` `onData`) into `mirui::surface::InputEvent`.

use std::collections::VecDeque;

use mirui::input::event::input::{
    InputEvent, KEY_A, KEY_BACKSPACE, KEY_C, KEY_DELETE, KEY_END, KEY_ESCAPE, KEY_HOME, KEY_LEFT,
    KEY_RETURN, KEY_RIGHT, KEY_TAB, KEY_UNKNOWN, KEY_V, KEY_X, KeyModifiers, PhysicalKey,
    PointerButton, PointerKind, TextCommitted,
};
use mirui::types::Fixed;

/// End marker for xterm bracketed-paste mode (`CSI 201 ~`).
/// All six bytes are pairwise distinct ASCII bytes, so matching across arbitrary
/// chunk boundaries only requires tracking the current matched prefix length (`0..=5`).
const PASTE_END: &[u8] = b"\x1b[201~";

/// Maximum bytes retained for a single bracketed-paste burst (64 KiB).
/// Excess bytes are dropped while still scanning for `PASTE_END` so input never locks up.
pub const MAX_PASTE_BYTES: usize = 64 * 1024;

/// Stateful VT100 / SGR-1006 input parser retaining bracketed-paste and UTF-8 burst scratch.
pub struct VtInputDecoder {
    in_paste: bool,
    paste_end_matched: u8,
    paste_trailing_cr: bool,
    paste_buf: String,
    text_buf: String,
}

impl Default for VtInputDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl VtInputDecoder {
    pub fn new() -> Self {
        Self {
            in_paste: false,
            paste_end_matched: 0,
            paste_trailing_cr: false,
            paste_buf: String::with_capacity(256),
            text_buf: String::with_capacity(64),
        }
    }

    pub fn reset(&mut self) {
        self.in_paste = false;
        self.paste_end_matched = 0;
        self.paste_trailing_cr = false;
        self.paste_buf.clear();
        self.text_buf.clear();
    }

    /// Decode a raw terminal UTF-8 chunk from `xterm.js` `onData` and push resulting
    /// `InputEvent`s onto `out`. Consecutive mouse hover / wheel events in the same chunk are
    /// coalesced so rapid pointer sweeps never starve rendering.
    pub fn decode(&mut self, data: &str, out: &mut VecDeque<InputEvent>) {
        let bytes = data.as_bytes();
        let mut i = 0;

        while i < bytes.len() {
            if self.in_paste {
                i += self.consume_paste(&bytes[i..], out);
                continue;
            }

            let b = bytes[i];

            if b == 0x1b {
                if i + 1 >= bytes.len() {
                    out.push_back(key_press(
                        KEY_ESCAPE,
                        Some(PhysicalKey::Escape),
                        KeyModifiers::default(),
                    ));
                    i += 1;
                    continue;
                }
                let next = bytes[i + 1];
                if next == b'[' && i + 2 < bytes.len() {
                    let consumed = self.decode_csi(&bytes[i + 2..], out);
                    i += 2 + consumed;
                    continue;
                } else if next == b'O'
                    && i + 2 < bytes.len()
                    && (0x40..=0x7e).contains(&bytes[i + 2])
                {
                    if let Some(ev) = decode_ss3(bytes[i + 2]) {
                        out.push_back(ev);
                    }
                    i += 3;
                    continue;
                } else if next == 0x1b {
                    out.push_back(key_press(
                        KEY_ESCAPE,
                        Some(PhysicalKey::Escape),
                        KeyModifiers::default(),
                    ));
                    i += 1;
                    continue;
                } else if next.is_ascii() {
                    let mods = KeyModifiers {
                        alt: true,
                        ..KeyModifiers::default()
                    };
                    if let Some(ev) = decode_single_byte_with_mods(next, mods) {
                        out.push_back(ev);
                    }
                    i += 2;
                    continue;
                }
                out.push_back(key_press(
                    KEY_ESCAPE,
                    Some(PhysicalKey::Escape),
                    KeyModifiers::default(),
                ));
                i += 1;
                continue;
            }

            if b < 0x20 || b == 0x7f {
                if let Some(ev) = decode_single_byte_with_mods(b, KeyModifiers::default()) {
                    out.push_back(ev);
                }
                i += 1;
                continue;
            }

            if b.is_ascii() {
                let ch = b as char;
                let mods = KeyModifiers {
                    shift: ch.is_ascii_uppercase(),
                    ..KeyModifiers::default()
                };
                out.push_back(key_press(u32::from(ch), map_ascii_physical(ch), mods));
                out.push_back(InputEvent::TextCommitted(TextCommitted::new(
                    ascii_static_str(b),
                )));
                i += 1;
                continue;
            }

            let start = i;
            while i < bytes.len() && bytes[i] >= 0x80 {
                i += 1;
            }
            if let Ok(non_ascii) = core::str::from_utf8(&bytes[start..i]) {
                self.text_buf.clear();
                self.text_buf.push_str(non_ascii);
                if !self.text_buf.is_empty() {
                    out.push_back(InputEvent::TextCommitted(TextCommitted::new(
                        self.text_buf.clone(),
                    )));
                }
            }
        }
    }

    fn consume_paste(&mut self, slice: &[u8], out: &mut VecDeque<InputEvent>) -> usize {
        let mut pos = 0;
        while pos < slice.len() {
            if self.paste_end_matched > 0 {
                let matched = usize::from(self.paste_end_matched);
                if slice[pos] == PASTE_END[matched] {
                    self.paste_end_matched += 1;
                    pos += 1;
                    if usize::from(self.paste_end_matched) == PASTE_END.len() {
                        self.in_paste = false;
                        self.paste_end_matched = 0;
                        self.paste_trailing_cr = false;
                        if !self.paste_buf.is_empty() {
                            let text = core::mem::take(&mut self.paste_buf);
                            out.push_back(InputEvent::TextCommitted(TextCommitted::new(text)));
                        }
                        return pos;
                    }
                    continue;
                }
                // Mismatch: emit the previously held ASCII prefix of `PASTE_END` as literal paste.
                if let Ok(prefix) = core::str::from_utf8(&PASTE_END[..matched]) {
                    self.append_paste_str(prefix);
                }
                self.paste_end_matched = 0;
            }

            let start = pos;
            while pos < slice.len() && slice[pos] != 0x1b {
                pos += 1;
            }
            if pos > start
                && let Ok(chunk) = core::str::from_utf8(&slice[start..pos])
            {
                self.append_paste_str(chunk);
            }
            if pos < slice.len() && slice[pos] == 0x1b {
                self.paste_end_matched = 1;
                pos += 1;
            }
        }
        pos
    }

    fn append_paste_str(&mut self, raw: &str) {
        for c in raw.chars() {
            if c == '\n' && self.paste_trailing_cr {
                self.paste_trailing_cr = false;
                continue;
            }
            self.paste_trailing_cr = false;
            if c == '\r' {
                self.paste_trailing_cr = true;
                if self.paste_buf.len() < MAX_PASTE_BYTES {
                    self.paste_buf.push('\n');
                }
            } else if self.paste_buf.len().saturating_add(c.len_utf8()) <= MAX_PASTE_BYTES {
                self.paste_buf.push(c);
            }
        }
    }

    fn decode_csi(&mut self, tail: &[u8], out: &mut VecDeque<InputEvent>) -> usize {
        if tail.starts_with(b"200~") {
            self.in_paste = true;
            self.paste_end_matched = 0;
            self.paste_trailing_cr = false;
            self.paste_buf.clear();
            return 4;
        }

        if tail[0] == b'I' {
            out.push_back(InputEvent::HostFocus { focused: true });
            return 1;
        }
        if tail[0] == b'O' {
            out.push_back(InputEvent::HostFocus { focused: false });
            return 1;
        }

        if tail[0] == b'<' {
            let mut end = 1;
            while end < tail.len() && end <= 64 && (tail[end].is_ascii_digit() || tail[end] == b';')
            {
                end += 1;
            }
            if end < tail.len() && (tail[end] == b'M' || tail[end] == b'm') {
                let pressed = tail[end] == b'M';
                if let Ok(params) = core::str::from_utf8(&tail[1..end]) {
                    let mut parts = params.split(';');
                    if let (Some(cb), Some(cx), Some(cy), None) = (
                        parts.next().and_then(|s| s.parse::<u16>().ok()),
                        parts.next().and_then(|s| s.parse::<u16>().ok()),
                        parts.next().and_then(|s| s.parse::<u16>().ok()),
                        parts.next(),
                    ) {
                        let x = Fixed::from_int(i32::from(cx.saturating_sub(1)));
                        let y = Fixed::from_int(i32::from(cy.saturating_sub(1)));
                        push_sgr_mouse(cb, pressed, x, y, out);
                    }
                }
                return end + 1;
            }
            // Malformed or truncated SGR-1006: stop cleanly at optional single ECMA-48 final
            // byte instead of scanning across unrelated subsequent text.
            if end < tail.len() && (0x40..=0x7e).contains(&tail[end]) {
                return end + 1;
            }
            return end;
        }

        // Standard ECMA-48 CSI grammar: parameter bytes (0x30..=0x3F),
        // intermediate bytes (0x20..=0x2F), then one final byte (0x40..=0x7E).
        let mut idx = 0;
        while idx < tail.len() && idx < 64 && (0x30..=0x3f).contains(&tail[idx]) {
            idx += 1;
        }
        let param_end = idx;
        while idx < tail.len() && idx < 72 && (0x20..=0x2f).contains(&tail[idx]) {
            idx += 1;
        }
        if idx >= tail.len() || !(0x40..=0x7e).contains(&tail[idx]) {
            // Unterminated or malformed CSI: consume only the invalid prefix so we neither emit
            // bogus Escape + literal parameter text nor swallow any following valid sequence.
            return idx;
        }
        let final_byte = tail[idx];
        let params_str = core::str::from_utf8(&tail[..param_end]).unwrap_or("");
        let mut p1: u16 = 0;
        let mut p2: u16 = 0;
        let mut parts = params_str.split(';');
        if let Some(first) = parts.next()
            && !first.is_empty()
        {
            p1 = first.parse().unwrap_or(0);
        }
        if let Some(second) = parts.next()
            && !second.is_empty()
        {
            p2 = second.parse().unwrap_or(0);
        }
        let mods = if p2 > 1 {
            decode_xterm_modifiers(p2)
        } else {
            KeyModifiers::default()
        };

        let ev = match final_byte {
            b'A' => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::ArrowUp), mods)),
            b'B' => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::ArrowDown), mods)),
            b'C' => Some(key_press(KEY_RIGHT, Some(PhysicalKey::ArrowRight), mods)),
            b'D' => Some(key_press(KEY_LEFT, Some(PhysicalKey::ArrowLeft), mods)),
            b'H' => Some(key_press(KEY_HOME, Some(PhysicalKey::Home), mods)),
            b'F' => Some(key_press(KEY_END, Some(PhysicalKey::End), mods)),
            b'Z' => {
                let mut m = mods;
                m.shift = true;
                Some(key_press(KEY_TAB, Some(PhysicalKey::Tab), m))
            }
            b'P' => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::F1), mods)),
            b'Q' => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::F2), mods)),
            b'R' => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::F3), mods)),
            b'S' => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::F4), mods)),
            b'~' => match p1 {
                1 | 7 => Some(key_press(KEY_HOME, Some(PhysicalKey::Home), mods)),
                2 => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::Insert), mods)),
                3 => Some(key_press(KEY_DELETE, Some(PhysicalKey::Delete), mods)),
                4 | 8 => Some(key_press(KEY_END, Some(PhysicalKey::End), mods)),
                5 => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::PageUp), mods)),
                6 => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::PageDown), mods)),
                15 => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::F5), mods)),
                17 => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::F6), mods)),
                18 => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::F7), mods)),
                19 => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::F8), mods)),
                20 => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::F9), mods)),
                21 => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::F10), mods)),
                23 => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::F11), mods)),
                24 => Some(key_press(KEY_UNKNOWN, Some(PhysicalKey::F12), mods)),
                _ => None,
            },
            b'u' => char::from_u32(u32::from(p1)).map(|c| {
                let logical = if mods.control || mods.meta {
                    ctrl_logical_code(c)
                } else {
                    u32::from(c)
                };
                key_press(logical, map_ascii_physical(c), mods)
            }),
            _ => None,
        };
        if let Some(event) = ev {
            out.push_back(event);
        }
        idx + 1
    }
}

fn push_sgr_mouse(cb: u16, pressed: bool, x: Fixed, y: Fixed, out: &mut VecDeque<InputEvent>) {
    if (cb & 64) != 0 {
        let (dx, dy) = match cb & 3 {
            0 => (Fixed::ZERO, Fixed::ONE),
            1 => (Fixed::ZERO, -Fixed::ONE),
            2 => (-Fixed::ONE, Fixed::ZERO),
            _ => (Fixed::ONE, Fixed::ZERO),
        };
        if let Some(InputEvent::Wheel {
            dx: prev_dx,
            dy: prev_dy,
            x: prev_x,
            y: prev_y,
        }) = out.back_mut()
        {
            *prev_dx += dx;
            *prev_dy += dy;
            *prev_x = x;
            *prev_y = y;
            return;
        }
        out.push_back(InputEvent::Wheel { dx, dy, x, y });
        return;
    }

    if (cb & 32) != 0 {
        if let Some(InputEvent::PointerMove {
            x: prev_x,
            y: prev_y,
            ..
        }) = out.back_mut()
        {
            *prev_x = x;
            *prev_y = y;
            return;
        }
        out.push_back(InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x,
            y,
        });
        return;
    }

    let button = match cb & 3 {
        0 => PointerButton::Primary,
        1 => PointerButton::Middle,
        2 => PointerButton::Secondary,
        _ => return,
    };

    if pressed {
        out.push_back(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button,
            x,
            y,
        });
    } else {
        out.push_back(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            button,
            x,
            y,
        });
    }
}

fn decode_ss3(byte: u8) -> Option<InputEvent> {
    let mods = KeyModifiers::default();
    Some(match byte {
        b'A' => key_press(KEY_UNKNOWN, Some(PhysicalKey::ArrowUp), mods),
        b'B' => key_press(KEY_UNKNOWN, Some(PhysicalKey::ArrowDown), mods),
        b'C' => key_press(KEY_RIGHT, Some(PhysicalKey::ArrowRight), mods),
        b'D' => key_press(KEY_LEFT, Some(PhysicalKey::ArrowLeft), mods),
        b'H' => key_press(KEY_HOME, Some(PhysicalKey::Home), mods),
        b'F' => key_press(KEY_END, Some(PhysicalKey::End), mods),
        b'M' => key_press(KEY_RETURN, Some(PhysicalKey::NumpadEnter), mods),
        b'P' => key_press(KEY_UNKNOWN, Some(PhysicalKey::F1), mods),
        b'Q' => key_press(KEY_UNKNOWN, Some(PhysicalKey::F2), mods),
        b'R' => key_press(KEY_UNKNOWN, Some(PhysicalKey::F3), mods),
        b'S' => key_press(KEY_UNKNOWN, Some(PhysicalKey::F4), mods),
        _ => return None,
    })
}

fn decode_single_byte_with_mods(byte: u8, mut mods: KeyModifiers) -> Option<InputEvent> {
    match byte {
        0x00 => {
            mods.control = true;
            Some(key_press(u32::from(b' '), Some(PhysicalKey::Space), mods))
        }
        b'\r' => Some(key_press(KEY_RETURN, Some(PhysicalKey::Enter), mods)),
        b'\t' => Some(key_press(KEY_TAB, Some(PhysicalKey::Tab), mods)),
        0x7f | 0x08 => Some(key_press(KEY_BACKSPACE, Some(PhysicalKey::Backspace), mods)),
        0x01..=0x1a => {
            mods.control = true;
            let ch = (b'a' + (byte - 1)) as char;
            Some(key_press(
                ctrl_logical_code(ch),
                map_ascii_physical(ch),
                mods,
            ))
        }
        0x20..=0x7e => {
            let ch = byte as char;
            if ch.is_ascii_uppercase() {
                mods.shift = true;
            }
            Some(key_press(u32::from(ch), map_ascii_physical(ch), mods))
        }
        _ => None,
    }
}

#[inline]
fn decode_xterm_modifiers(param: u16) -> KeyModifiers {
    let bits = param.saturating_sub(1);
    KeyModifiers {
        shift: (bits & 1) != 0,
        alt: (bits & 2) != 0,
        control: (bits & 4) != 0,
        meta: (bits & 8) != 0,
    }
}

#[inline]
fn key_press(code: u32, physical: Option<PhysicalKey>, modifiers: KeyModifiers) -> InputEvent {
    InputEvent::Key {
        code,
        physical,
        pressed: true,
        modifiers: Some(modifiers),
        repeat: Some(false),
    }
}

#[inline]
fn ctrl_logical_code(ch: char) -> u32 {
    match ch.to_ascii_lowercase() {
        'a' => KEY_A,
        'c' => KEY_C,
        'v' => KEY_V,
        'x' => KEY_X,
        other => u32::from(other),
    }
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

#[cfg(test)]
#[path = "../tests/unit/tui_vt_input.rs"]
mod tests;
