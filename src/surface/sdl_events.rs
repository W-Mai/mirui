use core::mem::MaybeUninit;

use crate::surface::{
    CursorIcon, InputEvent, MaximizeRequest, WindowChrome, WindowChromeInsets, WindowControl,
    WindowControlHost, WindowMode, WindowState, sdl_window_mode,
};
use crate::types::Fixed;
use sdl2::event::Event;

mod text_input;
pub(crate) use text_input::NativeTextInput;

/// Deduplicated SDL2 system cursor cache shared by `SdlSurface` and `SdlGpuSurface`.
#[derive(Default)]
pub(crate) struct SdlCursorCache {
    current: CursorIcon,
    active: Option<sdl2::mouse::Cursor>,
}

impl SdlCursorCache {
    pub(crate) fn set(&mut self, cursor: CursorIcon) {
        if self.current == cursor {
            return;
        }
        self.current = cursor;
        if let Ok(native) = sdl2::mouse::Cursor::from_system(sdl_system_cursor(cursor)) {
            native.set();
            self.active = Some(native);
        }
    }
}

pub(crate) const fn sdl_system_cursor(cursor: CursorIcon) -> sdl2::mouse::SystemCursor {
    use sdl2::mouse::SystemCursor;
    match cursor {
        CursorIcon::Default => SystemCursor::Arrow,
        CursorIcon::Pointer => SystemCursor::Hand,
        CursorIcon::Text => SystemCursor::IBeam,
        CursorIcon::ColResize => SystemCursor::SizeWE,
        CursorIcon::RowResize => SystemCursor::SizeNS,
        CursorIcon::NwseResize => SystemCursor::SizeNWSE,
        CursorIcon::NeswResize => SystemCursor::SizeNESW,
        CursorIcon::Grab | CursorIcon::Grabbing => SystemCursor::Hand,
        CursorIcon::Crosshair => SystemCursor::Crosshair,
        CursorIcon::NotAllowed => SystemCursor::No,
    }
}

/// Apply pre-creation [`WindowChrome`] flags onto an SDL2 [`sdl2::video::WindowBuilder`].
pub(crate) fn apply_sdl_builder_chrome(
    builder: &mut sdl2::video::WindowBuilder,
    chrome: WindowChrome,
) {
    #[cfg(target_os = "macos")]
    {
        if matches!(chrome, WindowChrome::Borderless) {
            builder.borderless();
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        if matches!(
            chrome,
            WindowChrome::Integrated { .. } | WindowChrome::Borderless
        ) {
            builder.borderless();
        }
    }
}

/// Apply post-creation platform chrome (macOS full-size transparent titlebar
/// keeping native traffic lights and rounded window glass).
pub(crate) fn apply_sdl_post_create_chrome(window: &sdl2::video::Window, chrome: WindowChrome) {
    #[cfg(target_os = "macos")]
    if let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window) {
        super::macos_chrome::apply_chrome(&ns_window, chrome);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (window, chrome);
}

/// Shared SDL2 window controller for `SdlSurface` and `SdlGpuSurface`.
pub(crate) struct SdlWindowController {
    chrome: WindowChrome,
    cursor: SdlCursorCache,
    window_control_host: Option<WindowControlHost>,
    close_requested: bool,
}

impl SdlWindowController {
    pub(crate) fn new(chrome: WindowChrome) -> Self {
        Self {
            chrome,
            cursor: SdlCursorCache::default(),
            window_control_host: None,
            close_requested: false,
        }
    }

    pub(crate) fn set_cursor(&mut self, cursor: CursorIcon) {
        self.cursor.set(cursor);
    }

    pub(crate) fn take_close_requested(&mut self) -> bool {
        core::mem::take(&mut self.close_requested)
    }

    pub(crate) fn chrome_insets(&self, window: &sdl2::video::Window) -> WindowChromeInsets {
        #[cfg(target_os = "macos")]
        {
            if let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window) {
                return super::macos_chrome::measure_chrome_insets(&ns_window, self.chrome);
            }
            match self.chrome {
                WindowChrome::Standard | WindowChrome::Borderless => WindowChromeInsets::ZERO,
                WindowChrome::Integrated { .. } => {
                    let is_fs = sdl_window_mode(window) == WindowMode::FullscreenDesktop;
                    WindowChromeInsets {
                        titlebar_height: Fixed::from_int(i32::from(
                            self.chrome.effective_titlebar_height(),
                        )),
                        leading: if is_fs {
                            Fixed::ZERO
                        } else {
                            Fixed::from_int(super::macos_chrome::DEFAULT_MACOS_LEADING_INSET)
                        },
                        trailing: Fixed::ZERO,
                    }
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = window;
            match self.chrome {
                WindowChrome::Standard | WindowChrome::Borderless => WindowChromeInsets::ZERO,
                WindowChrome::Integrated { .. } => WindowChromeInsets {
                    titlebar_height: Fixed::from_int(i32::from(
                        self.chrome.effective_titlebar_height(),
                    )),
                    leading: Fixed::ZERO,
                    trailing: Fixed::ZERO,
                },
            }
        }
    }

    pub(crate) fn screen_radius(&self, window: &sdl2::video::Window) -> Fixed {
        #[cfg(target_os = "macos")]
        {
            if let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window) {
                return super::macos_chrome::window_corner_radius(&ns_window, self.chrome);
            }
            if matches!(self.chrome, WindowChrome::Integrated { .. })
                && sdl_window_mode(window) != WindowMode::FullscreenDesktop
            {
                return Fixed::from_int(super::macos_chrome::DEFAULT_MACOS_CORNER_RADIUS);
            }
            Fixed::ZERO
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = window;
            Fixed::ZERO
        }
    }

    fn snapshot_state(&self, window: &sdl2::video::Window) -> WindowState {
        let fullscreen = sdl_window_mode(window) == WindowMode::FullscreenDesktop;
        WindowState {
            focused: window.has_input_focus(),
            maximized: window.is_maximized(),
            minimized: window.is_minimized(),
            fullscreen,
            chrome: self.chrome,
            chrome_insets: self.chrome_insets(window),
            available: true,
        }
    }

    pub(crate) fn window_control(&mut self, window: &sdl2::video::Window) -> WindowControl {
        let initial = self.snapshot_state(window);
        self.window_control_host
            .get_or_insert_with(|| WindowControlHost::new(initial))
            .control()
    }

    pub(crate) fn sync_state(&self, window: &sdl2::video::Window) {
        if let Some(host) = self.window_control_host.as_ref() {
            let snap = self.snapshot_state(window);
            host.observe_state(|state| *state = snap);
        }
    }

    pub(crate) fn on_window_event(
        &self,
        window: &sdl2::video::Window,
        event: sdl2::event::WindowEvent,
    ) {
        use sdl2::event::WindowEvent;
        if matches!(
            event,
            WindowEvent::Resized(..)
                | WindowEvent::SizeChanged(..)
                | WindowEvent::Restored
                | WindowEvent::Maximized
        ) {
            #[cfg(target_os = "macos")]
            if let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window) {
                super::macos_chrome::layout_traffic_lights(&ns_window, self.chrome);
            }
        }
        if matches!(
            event,
            WindowEvent::FocusGained
                | WindowEvent::FocusLost
                | WindowEvent::Maximized
                | WindowEvent::Minimized
                | WindowEvent::Restored
                | WindowEvent::Resized(..)
                | WindowEvent::SizeChanged(..)
        ) {
            self.sync_state(window);
        }
    }

    /// Drain pending [`WindowControl`] actions on the owning SDL window.
    /// Returns `true` when window close was requested.
    pub(crate) fn service_window_control(&mut self, window: &mut sdl2::video::Window) -> bool {
        let Some(host) = self.window_control_host.as_ref() else {
            return false;
        };
        let mut dirty = false;
        if let Some(title) = host.take_title() {
            let _ = window.set_title(&title);
        }
        if host.take_minimize() {
            window.minimize();
            dirty = true;
        }
        if let Some(req) = host.take_maximize() {
            let want_max = match req {
                MaximizeRequest::Set(val) => val,
                MaximizeRequest::Toggle => !window.is_maximized(),
            };
            if want_max {
                window.maximize();
            } else {
                window.restore();
            }
            dirty = true;
        }
        if host.take_drag() {
            #[cfg(target_os = "macos")]
            if let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window) {
                let _ = super::macos_chrome::perform_window_drag(&ns_window);
            }
        }
        // SDL2 does not expose an imperative drag-resize start call; drain cleanly.
        let _ = host.take_resize();
        if host.take_close() {
            self.close_requested = true;
            return true;
        }
        if dirty {
            self.sync_state(window);
        }
        false
    }
}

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
