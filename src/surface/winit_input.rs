//! Shared `winit 0.30` input, touch, modifier, and IME translation for desktop
//! and mobile `winit`-backed surfaces (`wgpu` and `softbuffer`).

use alloc::collections::VecDeque;
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase};
#[cfg(feature = "softbuffer")]
use winit::event::{KeyEvent, WindowEvent};
use winit::keyboard::{Key, NamedKey};
use winit::window::Window;

use super::{ExternalFile, InputEvent};
use crate::input::event::input::{
    KeyModifiers, PhysicalKey, PointerButton, PointerKind, WHEEL_LINE_PIXELS,
};
use crate::types::Fixed;
use crate::ui::text_input::{TextInputSession, TextInputState};

/// Shared file-drop hover counter for `winit`-backed surfaces (`SoftbufferSurface`,
/// `WgpuSurface`, `WgpuHost`).
#[derive(Default)]
pub(crate) struct WinitFileDropState {
    hovered_count: u16,
}

impl WinitFileDropState {
    pub(crate) fn on_hovered(&mut self, cursor: (Fixed, Fixed)) -> InputEvent {
        self.hovered_count = self.hovered_count.saturating_add(1);
        InputEvent::FileHovered {
            count: self.hovered_count,
            x: cursor.0,
            y: cursor.1,
        }
    }

    pub(crate) fn on_cancelled(&mut self) -> InputEvent {
        self.hovered_count = 0;
        InputEvent::FileHoverCancelled
    }

    pub(crate) fn on_dropped(&mut self, path: std::path::PathBuf) -> InputEvent {
        self.hovered_count = 0;
        InputEvent::FileDropped(ExternalFile::from_path(path))
    }
}

pub(crate) fn mouse_button(button: MouseButton) -> Option<PointerButton> {
    match button {
        MouseButton::Left => Some(PointerButton::Primary),
        MouseButton::Right => Some(PointerButton::Secondary),
        MouseButton::Middle => Some(PointerButton::Middle),
        MouseButton::Back | MouseButton::Forward | MouseButton::Other(_) => None,
    }
}

pub(crate) const MAX_NATIVE_TOUCHES: usize = 16;

pub(crate) struct NativeTouchMap<const N: usize> {
    slots: super::pointer_slots::PointerSlots<u64, N>,
}

impl<const N: usize> NativeTouchMap<N> {
    pub(crate) fn new() -> Self {
        Self {
            slots: super::pointer_slots::PointerSlots::new(),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.slots.clear();
    }

    pub(crate) fn input_event(
        &mut self,
        native_id: u64,
        phase: TouchPhase,
        x: Fixed,
        y: Fixed,
    ) -> Option<InputEvent> {
        let id = match phase {
            TouchPhase::Started => {
                if self.slots.get(native_id).is_some() {
                    return None;
                }
                self.slots.insert(native_id)?
            }
            TouchPhase::Moved => self.slots.get(native_id)?,
            TouchPhase::Ended | TouchPhase::Cancelled => self.slots.remove(native_id)?,
        };
        let event = match phase {
            TouchPhase::Started => InputEvent::PointerDown {
                kind: PointerKind::Touch,
                id,
                button: PointerButton::Primary,
                x,
                y,
            },
            TouchPhase::Moved => InputEvent::PointerMove {
                kind: PointerKind::Touch,
                id,
                x,
                y,
            },
            TouchPhase::Ended => InputEvent::PointerUp {
                kind: PointerKind::Touch,
                id,
                button: PointerButton::Primary,
                x,
                y,
            },
            TouchPhase::Cancelled => InputEvent::PointerCancel {
                kind: PointerKind::Touch,
                id,
                x,
                y,
            },
        };
        Some(event)
    }
}

#[derive(Default)]
pub(crate) struct NativeTextInput {
    requested: Option<TextInputState>,
    source: Option<TextInputSession>,
    composing: bool,
    pending_clear: Option<TextInputSession>,
    #[cfg(target_os = "macos")]
    macos_ime: Option<super::winit_macos_ime::ViewHook>,
}

impl NativeTextInput {
    pub(crate) fn attach_window(&mut self, window: &Window) {
        #[cfg(target_os = "macos")]
        {
            // Drop any previous registration before attaching so re-attaching the
            // same NSView never races drop-order with the new hook.
            self.macos_ime = None;
            self.macos_ime = super::winit_macos_ime::ViewHook::attach(window);
            if let Some(hook) = self.macos_ime.as_ref() {
                hook.set_active(self.requested.is_some());
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = window;
    }

    #[cfg(feature = "wgpu")]
    pub(crate) fn detach_window(&mut self) {
        #[cfg(target_os = "macos")]
        {
            self.macos_ime = None;
        }
    }

    pub(crate) fn set(&mut self, next: Option<TextInputState>, window: Option<&Window>) {
        #[cfg(target_os = "macos")]
        if self.macos_ime.is_none()
            && let Some(window) = window
        {
            self.macos_ime = super::winit_macos_ime::ViewHook::attach(window);
        }
        let next = next.filter(|state| state.ime_enabled);
        if self.requested == next {
            return;
        }
        let changed = self.requested.map(|state| state.session) != next.map(|state| state.session);
        if changed {
            self.pending_clear = None;
            self.composing = false;
            #[cfg(target_os = "macos")]
            if let Some(hook) = self.macos_ime.as_ref() {
                hook.clear();
            }
            if let Some(window) = window {
                if self.requested.is_some() {
                    window.set_ime_allowed(false);
                }
                if next.is_some() {
                    window.set_ime_allowed(true);
                }
            }
        }
        self.requested = next;
        #[cfg(target_os = "macos")]
        if let Some(hook) = self.macos_ime.as_ref() {
            hook.set_active(self.requested.is_some());
        }
        if let Some(window) = window {
            self.update_caret(window);
        }
    }

    fn update_caret(&self, window: &Window) {
        if let Some(caret) = self.requested.and_then(|state| state.caret) {
            window.set_ime_cursor_area(
                winit::dpi::LogicalPosition::new(caret.x.to_f32(), caret.y.to_f32()),
                winit::dpi::LogicalSize::new(caret.w.to_f32().max(1.0), caret.h.to_f32().max(1.0)),
            );
        }
    }

    pub(crate) fn composing(&self) -> bool {
        self.composing
    }

    pub(crate) fn keyboard_text(&mut self, text: &str) -> Option<InputEvent> {
        if self.composing || text.is_empty() {
            return None;
        }
        self.pending_clear = None;
        let text = alloc::string::String::from(text);
        Some(match self.requested {
            Some(state) => state.session.commit(text),
            None => crate::input::event::input::TextCommitted::new(text).into(),
        })
    }

    pub(crate) fn ime(&mut self, event: Ime) -> Option<InputEvent> {
        #[cfg(target_os = "macos")]
        if !matches!(event, Ime::Enabled)
            && let Some(hook) = self.macos_ime.as_ref()
        {
            hook.clear();
        }
        match event {
            Ime::Enabled => {
                self.source = self.requested.map(|state| state.session);
                self.composing = false;
                self.pending_clear = None;
                None
            }
            Ime::Preedit(text, selection) => {
                let source = self.source?;
                self.composing = !text.is_empty();
                self.pending_clear = text.is_empty().then_some(source);
                Some(source.preedit(text, selection.map(|(start, end)| start..end)))
            }
            Ime::Commit(text) => {
                let source = self.source?;
                self.composing = false;
                self.pending_clear = None;
                Some(source.commit(text))
            }
            Ime::Disabled => {
                self.composing = false;
                self.pending_clear = None;
                self.source.take().map(|source| source.cancel())
            }
        }
    }

    pub(crate) fn take_captured_insert_text(&mut self) -> Option<alloc::string::String> {
        #[cfg(target_os = "macos")]
        {
            self.macos_ime
                .as_ref()
                .and_then(super::winit_macos_ime::ViewHook::take_captured)
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    pub(crate) fn finish_batch(&mut self, event_queue: &mut VecDeque<InputEvent>) {
        if let Some(captured) = self.take_captured_insert_text()
            && let Some(event) = self.keyboard_text(&captured)
        {
            event_queue.push_back(event);
        }
        if let Some(source) = self.pending_clear.take() {
            self.composing = false;
            event_queue.push_back(source.cancel());
        }
    }
}

pub(crate) fn physical_to_logical(x: f64, y: f64, scale: f64) -> (Fixed, Fixed) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (
        Fixed::from_f32((x / scale) as f32),
        Fixed::from_f32((y / scale) as f32),
    )
}

pub(crate) fn wheel_delta(delta: MouseScrollDelta, scale: f64) -> (Fixed, Fixed) {
    match delta {
        MouseScrollDelta::LineDelta(x, y) => {
            let step = WHEEL_LINE_PIXELS.to_f32();
            (Fixed::from_f32(-x * step), Fixed::from_f32(y * step))
        }
        MouseScrollDelta::PixelDelta(p) => physical_to_logical(-p.x, p.y, scale),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn translate_keyboard_input(
    text_input: &mut NativeTextInput,
    modifiers: Option<KeyModifiers>,
    event_queue: &mut VecDeque<InputEvent>,
    key: &Key,
    state: ElementState,
    text: Option<&str>,
    repeat: bool,
    physical: Option<PhysicalKey>,
) -> bool {
    let captured = (!text_input.composing())
        .then(|| text_input.take_captured_insert_text())
        .flatten();
    translate_keyboard_input_with_captured(
        text_input,
        modifiers,
        event_queue,
        key,
        state,
        text,
        captured.as_deref(),
        repeat,
        physical,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn translate_keyboard_input_with_captured(
    text_input: &mut NativeTextInput,
    modifiers: Option<KeyModifiers>,
    event_queue: &mut VecDeque<InputEvent>,
    key: &Key,
    state: ElementState,
    text: Option<&str>,
    captured_insert_text: Option<&str>,
    repeat: bool,
    physical: Option<PhysicalKey>,
) -> bool {
    use crate::input::event::input::{
        KEY_BACK, KEY_BACKSPACE, KEY_DELETE, KEY_END, KEY_ESCAPE, KEY_HOME, KEY_LEFT, KEY_RETURN,
        KEY_RIGHT, KEY_TAB, KEY_UNKNOWN,
    };

    let shortcut = match key {
        Key::Character(text) => {
            crate::input::event::input::selection_shortcut_key(text, modifiers.unwrap_or_default())
        }
        _ => None,
    };
    let pressed = state == ElementState::Pressed;
    if text_input.composing() && pressed && shortcut.is_none() {
        return false;
    }
    let mut physical = physical;
    let code = match key {
        Key::Named(NamedKey::Backspace) => Some(KEY_BACKSPACE),
        Key::Named(NamedKey::Tab) => Some(KEY_TAB),
        Key::Named(NamedKey::Delete) => Some(KEY_DELETE),
        Key::Named(NamedKey::ArrowLeft) => Some(KEY_LEFT),
        Key::Named(NamedKey::ArrowRight) => Some(KEY_RIGHT),
        Key::Named(NamedKey::Home) => Some(KEY_HOME),
        Key::Named(NamedKey::End) => Some(KEY_END),
        Key::Named(NamedKey::Enter) => Some(KEY_RETURN),
        Key::Named(NamedKey::Escape) => Some(KEY_ESCAPE),
        Key::Named(NamedKey::BrowserBack) => {
            if physical.is_none() {
                physical = Some(PhysicalKey::BrowserBack);
            }
            Some(KEY_BACK)
        }
        _ => shortcut,
    };

    // Standalone `insertText:` payloads (e.g. a split closing bracket `]` right
    // before a synthetic Left Arrow, or text arriving before a KeyUp/shortcut)
    // must commit BEFORE the subsequent key event so caret movement lands inside.
    let flush_captured_before_key =
        captured_insert_text.is_some() && (!pressed || shortcut.is_some() || code.is_some());
    if flush_captured_before_key
        && let Some(inserted) = captured_insert_text
        && !inserted.chars().all(char::is_control)
        && let Some(event) = text_input.keyboard_text(inserted)
    {
        event_queue.push_back(event);
    }

    if code.is_some() || physical.is_some() {
        event_queue.push_back(InputEvent::Key {
            physical,
            code: code.unwrap_or(KEY_UNKNOWN),
            pressed,
            modifiers,
            repeat: Some(repeat),
        });
    }
    let effective_text = if flush_captured_before_key {
        None
    } else {
        captured_insert_text.or(text)
    };
    if pressed
        && shortcut.is_none()
        && let Some(text) = effective_text
        && !text.chars().all(char::is_control)
        && let Some(event) = text_input.keyboard_text(text)
    {
        event_queue.push_back(event);
    }
    false
}

/// Self-contained input event accumulator for `winit`-backed surfaces.
#[cfg(feature = "softbuffer")]
pub(crate) struct WinitInputState {
    event_queue: VecDeque<InputEvent>,
    last_cursor: (Fixed, Fixed),
    pending_move: Option<(Fixed, Fixed)>,
    native_touches: NativeTouchMap<MAX_NATIVE_TOUCHES>,
    modifiers: Option<KeyModifiers>,
    text_input: NativeTextInput,
    file_drop: WinitFileDropState,
}

#[cfg(feature = "softbuffer")]
/// Map `winit::window::Theme` to [`crate::ui::ColorScheme`].
#[inline]
pub(crate) const fn color_scheme_from_winit(theme: winit::window::Theme) -> crate::ui::ColorScheme {
    match theme {
        winit::window::Theme::Dark => crate::ui::ColorScheme::Dark,
        winit::window::Theme::Light => crate::ui::ColorScheme::Light,
    }
}

/// Map [`crate::ui::ColorScheme`] to `winit::window::Theme`.
#[inline]
pub(crate) const fn winit_theme_from_color_scheme(
    scheme: crate::ui::ColorScheme,
) -> winit::window::Theme {
    match scheme {
        crate::ui::ColorScheme::Dark => winit::window::Theme::Dark,
        crate::ui::ColorScheme::Light => winit::window::Theme::Light,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WinitEventOutcome {
    pub quit: bool,
    pub needs_redraw: bool,
}

#[cfg(feature = "softbuffer")]
impl WinitInputState {
    pub(crate) fn new() -> Self {
        Self {
            event_queue: VecDeque::new(),
            last_cursor: (Fixed::ZERO, Fixed::ZERO),
            pending_move: None,
            native_touches: NativeTouchMap::new(),
            modifiers: None,
            text_input: NativeTextInput::default(),
            file_drop: WinitFileDropState::default(),
        }
    }

    pub(crate) fn flush_pointer_move(&mut self) {
        if let Some((x, y)) = self.pending_move.take() {
            self.event_queue.push_back(InputEvent::PointerMove {
                kind: PointerKind::Mouse,
                id: 0,
                x,
                y,
            });
        }
    }

    pub(crate) fn poll_event(&mut self) -> Option<InputEvent> {
        self.flush_pointer_move();
        self.event_queue.pop_front()
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn push_event(&mut self, event: InputEvent) {
        self.flush_pointer_move();
        self.event_queue.push_back(event);
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.pending_move.is_some() || !self.event_queue.is_empty()
    }

    pub(crate) fn set_text_input(
        &mut self,
        state: Option<TextInputState>,
        window: Option<&Window>,
    ) {
        self.text_input.set(state, window);
    }

    pub(crate) fn attach_window(&mut self, window: &Window) {
        self.text_input.attach_window(window);
    }

    pub(crate) fn finish_input_batch(&mut self) {
        self.flush_pointer_move();
        self.text_input.finish_batch(&mut self.event_queue);
    }

    pub(crate) fn handle_window_event(
        &mut self,
        event: WindowEvent,
        scale: f64,
    ) -> WinitEventOutcome {
        if !matches!(event, WindowEvent::CursorMoved { .. }) {
            self.flush_pointer_move();
        }
        match event {
            WindowEvent::RedrawRequested => WinitEventOutcome {
                quit: false,
                needs_redraw: true,
            },
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.modifiers = None;
                    self.native_touches.clear();
                }
                self.event_queue
                    .push_back(InputEvent::HostFocus { focused });
                WinitEventOutcome::default()
            }
            WindowEvent::Occluded(occluded) => {
                if occluded {
                    self.native_touches.clear();
                }
                self.event_queue
                    .push_back(InputEvent::HostVisibility { visible: !occluded });
                WinitEventOutcome {
                    quit: false,
                    needs_redraw: !occluded,
                }
            }
            WindowEvent::CloseRequested => {
                self.event_queue.push_back(InputEvent::Quit);
                WinitEventOutcome {
                    quit: true,
                    needs_redraw: false,
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let (x, y) = physical_to_logical(position.x, position.y, scale);
                self.last_cursor = (x, y);
                self.pending_move = Some((x, y));
                WinitEventOutcome::default()
            }
            WindowEvent::CursorEntered { .. } => {
                self.event_queue.push_back(InputEvent::PointerEnter {
                    kind: PointerKind::Mouse,
                    id: 0,
                });
                WinitEventOutcome::default()
            }
            WindowEvent::CursorLeft { .. } => {
                self.event_queue.push_back(InputEvent::PointerLeave {
                    kind: PointerKind::Mouse,
                    id: 0,
                });
                WinitEventOutcome::default()
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if let Some(button) = mouse_button(button) {
                    let (x, y) = self.last_cursor;
                    let event = match state {
                        ElementState::Pressed => InputEvent::PointerDown {
                            kind: PointerKind::Mouse,
                            id: 0,
                            button,
                            x,
                            y,
                        },
                        ElementState::Released => InputEvent::PointerUp {
                            kind: PointerKind::Mouse,
                            id: 0,
                            button,
                            x,
                            y,
                        },
                    };
                    self.event_queue.push_back(event);
                }
                WinitEventOutcome::default()
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = wheel_delta(delta, scale);
                let (x, y) = self.last_cursor;
                if self.modifiers.is_some_and(|m| m.control || m.meta) {
                    self.event_queue.push_back(InputEvent::Magnify {
                        delta: Fixed::from_f32(dy.to_f32() * 0.005),
                        x,
                        y,
                    });
                } else {
                    self.event_queue
                        .push_back(InputEvent::Wheel { dx, dy, x, y });
                }
                WinitEventOutcome::default()
            }
            WindowEvent::PinchGesture { delta, .. } => {
                let (x, y) = self.last_cursor;
                self.event_queue.push_back(InputEvent::Magnify {
                    delta: Fixed::from_f32(delta as f32),
                    x,
                    y,
                });
                WinitEventOutcome::default()
            }
            WindowEvent::Touch(touch) => {
                let (x, y) = physical_to_logical(touch.location.x, touch.location.y, scale);
                if let Some(event) = self.native_touches.input_event(touch.id, touch.phase, x, y) {
                    self.event_queue.push_back(event);
                }
                WinitEventOutcome::default()
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key,
                        physical_key,
                        text,
                        state,
                        repeat,
                        ..
                    },
                ..
            } => {
                let quit = translate_keyboard_input(
                    &mut self.text_input,
                    self.modifiers,
                    &mut self.event_queue,
                    &logical_key,
                    state,
                    text.as_deref(),
                    repeat,
                    super::keyboard::from_winit(physical_key),
                );
                WinitEventOutcome {
                    quit,
                    needs_redraw: false,
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                let state = modifiers.state();
                self.modifiers = Some(KeyModifiers {
                    shift: state.shift_key(),
                    control: state.control_key(),
                    alt: state.alt_key(),
                    meta: state.super_key(),
                });
                WinitEventOutcome::default()
            }
            WindowEvent::Ime(event) => {
                if let Some(event) = self.text_input.ime(event) {
                    self.event_queue.push_back(event);
                }
                WinitEventOutcome::default()
            }
            WindowEvent::HoveredFile(_) => {
                let event = self.file_drop.on_hovered(self.last_cursor);
                self.event_queue.push_back(event);
                WinitEventOutcome::default()
            }
            WindowEvent::HoveredFileCancelled => {
                let event = self.file_drop.on_cancelled();
                self.event_queue.push_back(event);
                WinitEventOutcome::default()
            }
            WindowEvent::DroppedFile(path) => {
                let event = self.file_drop.on_dropped(path);
                self.event_queue.push_back(event);
                WinitEventOutcome::default()
            }
            WindowEvent::ThemeChanged(theme) => {
                self.event_queue.push_back(InputEvent::ColorSchemeChanged(
                    color_scheme_from_winit(theme),
                ));
                WinitEventOutcome::default()
            }
            _ => WinitEventOutcome::default(),
        }
    }
}
