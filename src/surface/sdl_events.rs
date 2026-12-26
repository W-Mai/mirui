use core::mem::MaybeUninit;

use crate::surface::InputEvent;
use sdl2::event::Event;

mod text_input;
pub(crate) use text_input::NativeTextInput;

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "android"
)))]
pub(crate) fn write_clipboard(
    video: &sdl2::VideoSubsystem,
    request: crate::ui::clipboard::ClipboardWrite,
) -> crate::ui::clipboard::ClipboardDispatch {
    use crate::ui::clipboard::{ClipboardDispatch, ClipboardError};
    let result = request.data().plain_text().and_then(|text| {
        if text.as_bytes().contains(&0) {
            return Err(ClipboardError::InvalidData);
        }
        video
            .clipboard()
            .set_clipboard_text(text)
            .map_err(|_| ClipboardError::Platform)
    });
    ClipboardDispatch::Complete(request.complete(result))
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "android"
)))]
pub(crate) fn read_clipboard(
    video: &sdl2::VideoSubsystem,
    request: crate::ui::clipboard::ClipboardRead,
) -> crate::ui::clipboard::ClipboardDispatch {
    use crate::ui::clipboard::{ClipboardData, ClipboardDispatch, ClipboardError};
    let result = if video.clipboard().has_clipboard_text() {
        video
            .clipboard()
            .clipboard_text()
            .map_err(|_| ClipboardError::Platform)
            .and_then(ClipboardData::owned_text)
    } else {
        Err(ClipboardError::Unsupported)
    };
    ClipboardDispatch::Complete(request.complete(result))
}

pub(crate) fn keyboard_input(event: &Event) -> Option<InputEvent> {
    use crate::input::event::input::*;
    use sdl2::keyboard::{Keycode, Mod};

    let (keycode, scancode, pressed, keymod, repeat) = match event {
        Event::KeyDown {
            keycode,
            scancode,
            keymod,
            repeat,
            ..
        } => (*keycode, *scancode, true, *keymod, *repeat),
        Event::KeyUp {
            keycode,
            scancode,
            keymod,
            repeat,
            ..
        } => (*keycode, *scancode, false, *keymod, *repeat),
        _ => return None,
    };
    let modifiers = KeyModifiers {
        shift: keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD),
        control: keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD),
        alt: keymod.intersects(Mod::LALTMOD | Mod::RALTMOD),
        meta: keymod.intersects(Mod::LGUIMOD | Mod::RGUIMOD),
    };
    let physical = scancode.and_then(super::keyboard::from_sdl);
    let code = match keycode {
        Some(Keycode::Backspace) => KEY_BACKSPACE,
        Some(Keycode::Tab) => KEY_TAB,
        Some(Keycode::Delete) => KEY_DELETE,
        Some(Keycode::Left) => KEY_LEFT,
        Some(Keycode::Right) => KEY_RIGHT,
        Some(Keycode::Home) => KEY_HOME,
        Some(Keycode::End) => KEY_END,
        Some(Keycode::Return | Keycode::KpEnter) => KEY_RETURN,
        Some(Keycode::A) => selection_shortcut_key("a", modifiers).unwrap_or(KEY_UNKNOWN),
        Some(Keycode::C) => selection_shortcut_key("c", modifiers).unwrap_or(KEY_UNKNOWN),
        Some(Keycode::V) => selection_shortcut_key("v", modifiers).unwrap_or(KEY_UNKNOWN),
        Some(Keycode::X) => selection_shortcut_key("x", modifiers).unwrap_or(KEY_UNKNOWN),
        Some(Keycode::Escape) => KEY_ESCAPE,
        Some(Keycode::AcBack) => KEY_BACK,
        _ => KEY_UNKNOWN,
    };
    if code == KEY_UNKNOWN && physical.is_none() {
        return None;
    }
    Some(InputEvent::Key {
        physical,
        code,
        pressed,
        modifiers: Some(modifiers),
        repeat: Some(repeat),
    })
}

pub(crate) fn init() -> Result<sdl2::Sdl, String> {
    sdl2::hint::set_with_priority("SDL_RENDER_BATCHING", "1", &sdl2::hint::Hint::Default);
    #[cfg(target_os = "macos")]
    sdl2::hint::set("SDL_MAC_SCROLL_MOMENTUM", "1");
    sdl2::init()
}

pub(crate) fn mouse_button(
    button: sdl2::mouse::MouseButton,
) -> Option<crate::input::event::input::PointerButton> {
    use crate::input::event::input::PointerButton;
    use sdl2::mouse::MouseButton;
    match button {
        MouseButton::Left => Some(PointerButton::Primary),
        MouseButton::Right => Some(PointerButton::Secondary),
        MouseButton::Middle => Some(PointerButton::Middle),
        MouseButton::X1 | MouseButton::X2 | MouseButton::Unknown => None,
    }
}

pub(crate) fn wheel_input(
    dx: f32,
    dy: f32,
    x: impl Into<crate::types::Fixed>,
    y: impl Into<crate::types::Fixed>,
) -> crate::input::event::input::InputEvent {
    use crate::types::Fixed;
    let step = crate::input::event::input::WHEEL_LINE_PIXELS.to_f32();
    crate::input::event::input::InputEvent::Wheel {
        dx: Fixed::from_f32(dx * step),
        dy: Fixed::from_f32(dy * step),
        x: x.into(),
        y: y.into(),
    }
}

pub(crate) fn host_window_input(
    event: sdl2::event::WindowEvent,
) -> Option<crate::surface::InputEvent> {
    use crate::surface::InputEvent;
    use sdl2::event::WindowEvent;
    match event {
        WindowEvent::FocusLost => Some(InputEvent::HostFocus { focused: false }),
        WindowEvent::FocusGained => Some(InputEvent::HostFocus { focused: true }),
        WindowEvent::Hidden | WindowEvent::Minimized => {
            Some(InputEvent::HostVisibility { visible: false })
        }
        WindowEvent::Shown | WindowEvent::Restored => {
            Some(InputEvent::HostVisibility { visible: true })
        }
        _ => None,
    }
}

pub(crate) fn pointer_window_input(event: sdl2::event::WindowEvent) -> Option<InputEvent> {
    use crate::surface::PointerKind;
    use sdl2::event::WindowEvent;
    match event {
        WindowEvent::Enter => Some(InputEvent::PointerEnter {
            kind: PointerKind::Mouse,
            id: 0,
        }),
        WindowEvent::Leave => Some(InputEvent::PointerLeave {
            kind: PointerKind::Mouse,
            id: 0,
        }),
        _ => None,
    }
}

fn supported_event_type(kind: u32) -> bool {
    // SDL2 defines only Window (0x200) and SysWM (0x201) in this range.
    !(0x202..0x300).contains(&kind)
}

pub(crate) fn poll() -> Option<Event> {
    loop {
        let mut raw = MaybeUninit::uninit();
        if unsafe { sdl2::sys::SDL_PollEvent(raw.as_mut_ptr()) } != 1 {
            return None;
        }
        let raw = unsafe { raw.assume_init() };
        if let Some(event) = decode_event(raw) {
            return Some(event);
        }
    }
}

fn decode_event(raw: sdl2::sys::SDL_Event) -> Option<Event> {
    let kind = unsafe { raw.type_ };
    let user = sdl2::sys::SDL_EventType::SDL_USEREVENT as u32;
    let last = sdl2::sys::SDL_EventType::SDL_LASTEVENT as u32;
    if (user..last).contains(&kind) {
        // Registered IDs are a numeric range, not SDL_EventType enum discriminants.
        let event = unsafe { raw.user };
        return Some(Event::User {
            timestamp: event.timestamp,
            window_id: event.windowID,
            type_: kind,
            code: event.code,
            data1: event.data1,
            data2: event.data2,
        });
    }
    supported_event_type(kind).then(|| Event::from_ll(raw))
}

#[cfg(test)]
#[path = "../../tests/unit/surface/sdl_events.rs"]
mod tests;
