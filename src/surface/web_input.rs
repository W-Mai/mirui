use crate::input::event::input::{
    KEY_BACK, KEY_BACKSPACE, KEY_DELETE, KEY_END, KEY_ESCAPE, KEY_HOME, KEY_LEFT, KEY_RETURN,
    KEY_RIGHT, KEY_TAB, KEY_UNKNOWN, Key, KeyModifiers, PhysicalKey, PointerButton, PointerKind,
    TextCommitted, WHEEL_LINE_PIXELS,
};
use crate::types::Fixed;
use alloc::string::String;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TextInputAction {
    Preview,
    Commit,
    Ignore,
}

#[derive(Clone, Copy)]
pub(super) enum KeyboardSource {
    Canvas,
    TextInput,
}

pub(super) struct KeyboardInput {
    pub key: Option<Key>,
    pub text: Option<TextCommitted>,
    pub prevent_default: bool,
}

pub(super) fn text_input_action(composing: bool, input_type: &str) -> TextInputAction {
    if input_type == "insertFromPaste" {
        TextInputAction::Ignore
    } else if composing {
        TextInputAction::Preview
    } else if input_type == "insertText" {
        TextInputAction::Commit
    } else {
        TextInputAction::Ignore
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn keyboard_input(
    source: KeyboardSource,
    key: String,
    pressed: bool,
    modifiers: KeyModifiers,
    repeat: bool,
    composing: bool,
    physical: Option<PhysicalKey>,
    capture_navigation_keys: bool,
) -> KeyboardInput {
    let mut input = KeyboardInput {
        key: None,
        text: None,
        prevent_default: false,
    };
    let shortcut = crate::input::event::input::selection_shortcut_key(&key, modifiers);
    if composing && shortcut.is_none() {
        return input;
    }
    let code = match key.as_str() {
        "Backspace" => Some(KEY_BACKSPACE),
        "Tab" => Some(KEY_TAB),
        "Delete" => Some(KEY_DELETE),
        "ArrowLeft" => Some(KEY_LEFT),
        "ArrowRight" => Some(KEY_RIGHT),
        "Home" => Some(KEY_HOME),
        "End" => Some(KEY_END),
        "Enter" => Some(KEY_RETURN),
        "Escape" => Some(KEY_ESCAPE),
        "BrowserBack" => Some(KEY_BACK),
        _ => shortcut,
    };
    if code.is_some() || physical.is_some() {
        input.key = Some(Key {
            physical,
            code: code.unwrap_or(KEY_UNKNOWN),
            pressed,
            modifiers: Some(modifiers),
            repeat: Some(repeat),
        });
    }
    let nav_captured = capture_navigation_keys
        && matches!(source, KeyboardSource::Canvas)
        && (matches!(
            key.as_str(),
            "Tab"
                | " "
                | "Spacebar"
                | "ArrowUp"
                | "ArrowDown"
                | "ArrowLeft"
                | "ArrowRight"
                | "PageUp"
                | "PageDown"
                | "Home"
                | "End"
        ) || (modifiers.alt && key == "Enter"));
    input.prevent_default = (code.is_some() && code != Some(KEY_TAB)) || nav_captured;
    if code.is_none()
        && matches!(source, KeyboardSource::Canvas)
        && pressed
        && !modifiers.control
        && !modifiers.meta
    {
        let mut chars = key.chars();
        if chars.next().is_some_and(|ch| !ch.is_control()) && chars.next().is_none() {
            input.text = Some(TextCommitted::new(key));
            input.prevent_default = true;
        }
    }
    input
}

pub(super) fn pointer_button(kind: PointerKind, button: i16) -> Option<PointerButton> {
    if kind != PointerKind::Mouse {
        return Some(PointerButton::Primary);
    }
    match button {
        0 => Some(PointerButton::Primary),
        1 => Some(PointerButton::Middle),
        2 => Some(PointerButton::Secondary),
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub(super) enum PointerPhase {
    Down,
    Move,
    Up,
    Cancel,
    Enter,
    Leave,
}

pub(super) struct WebPointers {
    slots: super::pointer_slots::PointerSlots<i32, 16>,
    down: u32,
    outside: u32,
}

impl WebPointers {
    pub(super) fn new() -> Self {
        Self {
            slots: super::pointer_slots::PointerSlots::new(),
            down: 0,
            outside: 0,
        }
    }

    pub(super) fn clear(&mut self) {
        self.slots.clear();
        self.down = 0;
        self.outside = 0;
    }

    pub(super) fn translate(
        &mut self,
        native_id: i32,
        kind: PointerKind,
        phase: PointerPhase,
    ) -> Option<u8> {
        let id = if kind == PointerKind::Mouse {
            0
        } else {
            match phase {
                PointerPhase::Down => self.slots.insert(native_id)?,
                PointerPhase::Move | PointerPhase::Enter if kind == PointerKind::Pen => {
                    self.slots.insert(native_id)?
                }
                _ => self.slots.get(native_id)?,
            }
        };
        let mask = 1 << id;
        match phase {
            PointerPhase::Down => {
                if self.down & mask != 0 {
                    return None;
                }
                self.down |= mask;
                self.outside &= !mask;
            }
            PointerPhase::Up | PointerPhase::Cancel => {
                if self.down & mask == 0 {
                    return None;
                }
                self.down &= !mask;
                if kind != PointerKind::Mouse
                    && (kind != PointerKind::Pen
                        || self.outside & mask != 0
                        || matches!(phase, PointerPhase::Cancel))
                {
                    self.slots.remove(native_id);
                }
            }
            PointerPhase::Leave => {
                self.outside |= mask;
                if self.down & mask == 0 && kind != PointerKind::Mouse {
                    self.slots.remove(native_id);
                }
            }
            PointerPhase::Enter => self.outside &= !mask,
            PointerPhase::Move => {}
        }
        Some(id)
    }
}

pub(super) fn wheel_delta(
    dx: f64,
    dy: f64,
    mode: u32,
    css_size: (f64, f64),
    logical_size: Option<(u16, u16)>,
) -> Option<(Fixed, Fixed)> {
    let (width, height) = css_size;
    if !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
        || !dx.is_finite()
        || !dy.is_finite()
    {
        return None;
    }
    let (logical_width, logical_height) = logical_size
        .map(|(width, height)| (f64::from(width), f64::from(height)))
        .unwrap_or(css_size);
    let (unit_x, unit_y) = match mode {
        0 => (logical_width / width, logical_height / height), // DOM_DELTA_PIXEL
        1 => {
            let step = f64::from(WHEEL_LINE_PIXELS.to_f32());
            (step, step)
        }
        2 => (logical_width, logical_height), // DOM_DELTA_PAGE
        _ => return None,
    };
    Some((
        Fixed::from_f32((dx * unit_x) as f32),
        Fixed::from_f32((-dy * unit_y) as f32),
    ))
}

pub(super) fn wheel_delta_presented(
    dx: f64,
    dy: f64,
    mode: u32,
    css_size: (f64, f64),
    resolved: super::ResolvedPresentation,
) -> Option<(Fixed, Fixed)> {
    let (width, height) = css_size;
    if !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
        || !dx.is_finite()
        || !dy.is_finite()
    {
        return None;
    }
    match mode {
        0 => Some(resolved.map_host_delta(
            Fixed::from_f32(dx as f32),
            Fixed::from_f32(-dy as f32),
            (
                Fixed::from_f32(width as f32),
                Fixed::from_f32(height as f32),
            ),
        )),
        1 => {
            let step = f64::from(WHEEL_LINE_PIXELS.to_f32());
            Some((
                Fixed::from_f32((dx * step) as f32),
                Fixed::from_f32((-dy * step) as f32),
            ))
        }
        2 => Some((
            Fixed::from_f32((dx * f64::from(resolved.logical_width)) as f32),
            Fixed::from_f32((-dy * f64::from(resolved.logical_height)) as f32),
        )),
        _ => None,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/web_input.rs"]
mod tests;
