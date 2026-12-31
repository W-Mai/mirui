use core::mem::MaybeUninit;

use crate::surface::{
    CursorIcon, ExternalFile, InputEvent, MaximizeRequest, WindowChrome, WindowChromeInsets,
    WindowControl, WindowControlHost, WindowMode, WindowState, sdl_window_mode,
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

/// Shared SDL2 file-drop state translating `DropBegin` / `DropFile` / `DropComplete`.
#[derive(Default)]
pub(crate) struct SdlFileDropState {
    active: bool,
    dropped_any: bool,
}

impl SdlFileDropState {
    pub(crate) fn translate(&mut self, event: &Event, x: Fixed, y: Fixed) -> Option<InputEvent> {
        match event {
            Event::DropBegin { .. } => {
                self.active = true;
                self.dropped_any = false;
                Some(InputEvent::FileHovered { count: 1, x, y })
            }
            Event::DropFile { filename, .. } => {
                self.dropped_any = true;
                Some(InputEvent::FileDropped(ExternalFile::from_path(
                    std::path::PathBuf::from(filename),
                )))
            }
            Event::DropComplete { .. } => {
                let cancelled = self.active && !self.dropped_any;
                self.active = false;
                self.dropped_any = false;
                cancelled.then_some(InputEvent::FileHoverCancelled)
            }
            _ => None,
        }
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
    cached_chrome_insets: WindowChromeInsets,
    cached_screen_radius: Fixed,
    window_control_host: Option<WindowControlHost>,
    close_requested: bool,
    last_window_theme: Option<Option<crate::ui::ColorScheme>>,
    #[cfg(target_os = "macos")]
    last_system_scheme: Option<crate::ui::ColorScheme>,
    #[cfg(target_os = "macos")]
    pending_scheme: Option<crate::ui::ColorScheme>,
    #[cfg(target_os = "macos")]
    last_scheme_check: std::time::Instant,
}

impl SdlWindowController {
    pub(crate) fn new(chrome: WindowChrome) -> Self {
        Self {
            chrome,
            cursor: SdlCursorCache::default(),
            cached_chrome_insets: WindowChromeInsets::ZERO,
            cached_screen_radius: Fixed::ZERO,
            window_control_host: None,
            close_requested: false,
            last_window_theme: None,
            #[cfg(target_os = "macos")]
            last_system_scheme: super::macos_chrome::system_color_scheme(),
            #[cfg(target_os = "macos")]
            pending_scheme: None,
            #[cfg(target_os = "macos")]
            last_scheme_check: std::time::Instant::now(),
        }
    }

    pub(crate) fn color_scheme(&self) -> Option<crate::ui::ColorScheme> {
        #[cfg(target_os = "macos")]
        {
            super::macos_chrome::system_color_scheme()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    #[cfg(target_os = "macos")]
    fn refresh_system_color_scheme(&mut self, force: bool) {
        const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);
        if !force && self.last_scheme_check.elapsed() < POLL_INTERVAL {
            return;
        }
        self.last_scheme_check = std::time::Instant::now();
        if let Some(current) = super::macos_chrome::system_color_scheme()
            && self.last_system_scheme != Some(current)
        {
            self.last_system_scheme = Some(current);
            self.pending_scheme = Some(current);
        }
    }

    pub(crate) fn poll_color_scheme_change(&mut self) -> Option<crate::ui::ColorScheme> {
        #[cfg(target_os = "macos")]
        {
            self.refresh_system_color_scheme(false);
            self.pending_scheme.take()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    pub(crate) fn set_window_theme(
        &mut self,
        window: &sdl2::video::Window,
        scheme: Option<crate::ui::ColorScheme>,
    ) {
        if self.last_window_theme == Some(scheme) {
            return;
        }
        self.last_window_theme = Some(scheme);
        #[cfg(target_os = "macos")]
        if let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window) {
            super::macos_chrome::set_window_appearance(&ns_window, scheme);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = window;
    }

    pub(crate) fn set_cursor(&mut self, cursor: CursorIcon) {
        self.cursor.set(cursor);
    }

    pub(crate) fn take_close_requested(&mut self) -> bool {
        core::mem::take(&mut self.close_requested)
    }

    /// Re-query platform chrome insets and window corner radius on lifecycle
    /// changes (creation, resize, restore/maximize, fullscreen mode change).
    /// Zero work in `Standard` or `Borderless` chrome modes.
    pub(crate) fn refresh_chrome_metrics(&mut self, window: &sdl2::video::Window) {
        if !matches!(self.chrome, WindowChrome::Integrated { .. }) {
            self.cached_chrome_insets = WindowChromeInsets::ZERO;
            self.cached_screen_radius = Fixed::ZERO;
            return;
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window) {
                self.cached_chrome_insets =
                    super::macos_chrome::measure_chrome_insets(&ns_window, self.chrome);
                self.cached_screen_radius =
                    super::macos_chrome::window_corner_radius(&ns_window, self.chrome);
                return;
            }
            let is_fs = sdl_window_mode(window) == WindowMode::FullscreenDesktop;
            self.cached_chrome_insets = WindowChromeInsets {
                titlebar_height: Fixed::from_int(i32::from(
                    self.chrome.effective_titlebar_height(),
                )),
                leading: if is_fs {
                    Fixed::ZERO
                } else {
                    Fixed::from_int(super::macos_chrome::DEFAULT_MACOS_LEADING_INSET)
                },
                trailing: Fixed::ZERO,
            };
            self.cached_screen_radius = if is_fs {
                Fixed::ZERO
            } else {
                Fixed::from_int(super::macos_chrome::DEFAULT_MACOS_CORNER_RADIUS)
            };
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = window;
            self.cached_chrome_insets = WindowChromeInsets {
                titlebar_height: Fixed::from_int(i32::from(
                    self.chrome.effective_titlebar_height(),
                )),
                leading: Fixed::ZERO,
                trailing: Fixed::ZERO,
            };
            self.cached_screen_radius = Fixed::ZERO;
        }
    }

    #[inline]
    pub(crate) fn chrome_insets(&self) -> WindowChromeInsets {
        self.cached_chrome_insets
    }

    #[inline]
    pub(crate) fn screen_radius(&self) -> Fixed {
        self.cached_screen_radius
    }

    fn snapshot_state(&self, window: &sdl2::video::Window) -> WindowState {
        let fullscreen = sdl_window_mode(window) == WindowMode::FullscreenDesktop;
        WindowState {
            focused: window.has_input_focus(),
            maximized: window.is_maximized(),
            minimized: window.is_minimized(),
            fullscreen,
            chrome: self.chrome,
            chrome_insets: self.cached_chrome_insets,
            available: true,
        }
    }

    pub(crate) fn window_control(&mut self, window: &sdl2::video::Window) -> WindowControl {
        self.refresh_chrome_metrics(window);
        let initial = self.snapshot_state(window);
        self.window_control_host
            .get_or_insert_with(|| WindowControlHost::new(initial))
            .control()
    }

    pub(crate) fn sync_state(&mut self, window: &sdl2::video::Window) {
        self.refresh_chrome_metrics(window);
        if let Some(host) = self.window_control_host.as_ref() {
            let snap = self.snapshot_state(window);
            host.observe_state(|state| *state = snap);
        }
    }

    pub(crate) fn on_window_event(
        &mut self,
        window: &sdl2::video::Window,
        event: sdl2::event::WindowEvent,
    ) {
        use sdl2::event::WindowEvent;
        #[cfg(target_os = "macos")]
        if matches!(
            event,
            WindowEvent::Exposed
                | WindowEvent::FocusGained
                | WindowEvent::Restored
                | WindowEvent::Shown
        ) {
            self.refresh_system_color_scheme(true);
        }
        if matches!(
            event,
            WindowEvent::Resized(..)
                | WindowEvent::SizeChanged(..)
                | WindowEvent::Restored
                | WindowEvent::Maximized
                | WindowEvent::DisplayChanged(..)
        ) {
            #[cfg(target_os = "macos")]
            if matches!(self.chrome, WindowChrome::Integrated { .. })
                && let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window)
            {
                super::macos_chrome::layout_traffic_lights(&ns_window, self.chrome);
            }
            self.sync_state(window);
        } else if matches!(
            event,
            WindowEvent::FocusGained | WindowEvent::FocusLost | WindowEvent::Minimized
        ) {
            if let Some(host) = self.window_control_host.as_ref() {
                let snap = self.snapshot_state(window);
                host.observe_state(|state| *state = snap);
            }
        }
    }

    /// Drain pending [`WindowControl`] actions on the owning SDL window.
    /// Close requests latch `self.close_requested`, drained once by `poll_event()`.
    pub(crate) fn service_window_control(&mut self, window: &mut sdl2::video::Window) {
        let Some(host) = self.window_control_host.as_ref() else {
            return;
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
            match req {
                MaximizeRequest::Set(val) => {
                    if val {
                        window.maximize();
                    } else {
                        window.restore();
                    }
                    dirty = true;
                }
                MaximizeRequest::Toggle => {
                    if window.is_maximized() {
                        window.restore();
                    } else {
                        window.maximize();
                    }
                    dirty = true;
                }
                MaximizeRequest::TitlebarDoubleClick => {
                    #[cfg(target_os = "macos")]
                    {
                        if let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window)
                        {
                            if super::macos_chrome::perform_titlebar_double_click(&ns_window) {
                                dirty = true;
                            }
                        } else if window.is_maximized() {
                            window.restore();
                            dirty = true;
                        } else {
                            window.maximize();
                            dirty = true;
                        }
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        if window.is_maximized() {
                            window.restore();
                        } else {
                            window.maximize();
                        }
                        dirty = true;
                    }
                }
            }
        }
        if host.take_drag() {
            #[cfg(target_os = "macos")]
            if let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window) {
                let _ = super::macos_chrome::perform_window_drag(&ns_window);
            }
            #[cfg(target_os = "windows")]
            start_windows_move_resize(window, None);
            #[cfg(target_os = "linux")]
            start_x11_move_resize(window, None);
        }
        if let Some(edge) = host.take_resize() {
            #[cfg(target_os = "windows")]
            start_windows_move_resize(window, Some(edge));
            #[cfg(target_os = "linux")]
            start_x11_move_resize(window, Some(edge));
            #[cfg(not(any(target_os = "windows", target_os = "linux")))]
            let _ = edge;
        }
        if host.take_close() {
            self.close_requested = true;
            return;
        }
        if dirty {
            self.sync_state(window);
        }
    }
}

#[cfg(target_os = "windows")]
fn start_windows_move_resize(
    window: &sdl2::video::Window,
    edge: Option<crate::surface::ResizeEdge>,
) {
    use crate::surface::ResizeEdge;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::HWND,
        UI::{
            Input::KeyboardAndMouse::ReleaseCapture,
            WindowsAndMessaging::{
                HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTLEFT, HTRIGHT, HTTOP,
                HTTOPLEFT, HTTOPRIGHT, SendMessageW, WM_NCLBUTTONDOWN,
            },
        },
    };

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = win32.hwnd.get() as HWND;
    let hit_test = match edge {
        None => HTCAPTION,
        Some(ResizeEdge::North) => HTTOP,
        Some(ResizeEdge::South) => HTBOTTOM,
        Some(ResizeEdge::West) => HTLEFT,
        Some(ResizeEdge::East) => HTRIGHT,
        Some(ResizeEdge::NorthWest) => HTTOPLEFT,
        Some(ResizeEdge::NorthEast) => HTTOPRIGHT,
        Some(ResizeEdge::SouthWest) => HTBOTTOMLEFT,
        Some(ResizeEdge::SouthEast) => HTBOTTOMRIGHT,
    };
    // SAFETY: `hwnd` was obtained from `HasWindowHandle` for the live SDL2 window on
    // the UI thread; releasing capture and sending `WM_NCLBUTTONDOWN` with a standard
    // `HT*` hit-test code starts the OS move/resize loop without dereferencing pointers.
    unsafe {
        let _ = ReleaseCapture();
        let _ = SendMessageW(hwnd, WM_NCLBUTTONDOWN, hit_test as usize, 0);
    }
}

#[cfg(target_os = "linux")]
fn start_x11_move_resize(window: &sdl2::video::Window, edge: Option<crate::surface::ResizeEdge>) {
    use crate::surface::ResizeEdge;
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    use std::ffi::CStr;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        CLIENT_MESSAGE_EVENT, ClientMessageData, ClientMessageEvent, ConnectionExt, EventMask,
    };

    let (Ok(display), Ok(win)) = (window.display_handle(), window.window_handle()) else {
        return;
    };
    let (RawDisplayHandle::Xlib(xlib_disp), RawWindowHandle::Xlib(xlib_win)) =
        (display.as_raw(), win.as_raw())
    else {
        // SDL2 does not expose Wayland `xdg_toplevel::move`/`resize` input serials.
        return;
    };
    let Some(display_ptr) = xlib_disp.display else {
        return;
    };
    let Ok(xlib) = x11_dl::xlib::Xlib::open() else {
        return;
    };
    let display_raw = display_ptr.as_ptr().cast();
    // SAFETY: `display_raw` is borrowed from the live SDL2 X11 window for this call.
    // `XUngrabPointer` + `XFlush` releases SDL2's passive button grab so the window
    // manager can accept `_NET_WM_MOVERESIZE`, and `XDisplayString` returns a live
    // display-owned NUL-terminated string.
    let display_name = unsafe {
        let _ = (xlib.XUngrabPointer)(display_raw, x11_dl::xlib::CurrentTime);
        let _ = (xlib.XFlush)(display_raw);
        let name_ptr = (xlib.XDisplayString)(display_raw);
        if name_ptr.is_null() {
            None
        } else {
            CStr::from_ptr(name_ptr).to_str().ok().map(str::to_owned)
        }
    };
    let Ok((conn, default_screen)) = x11rb::connect(display_name.as_deref()) else {
        return;
    };
    let screen_num = usize::try_from(xlib_disp.screen).unwrap_or(default_screen);
    let Some(screen) = conn.setup().roots.get(screen_num) else {
        return;
    };
    let root = screen.root;
    let Ok(atom_cookie) = conn.intern_atom(false, b"_NET_WM_MOVERESIZE") else {
        return;
    };
    let Ok(atom_reply) = atom_cookie.reply() else {
        return;
    };
    let Ok(ptr_cookie) = conn.query_pointer(root) else {
        return;
    };
    let Ok(ptr) = ptr_cookie.reply() else {
        return;
    };
    let direction: u32 = match edge {
        Some(ResizeEdge::NorthWest) => 0,
        Some(ResizeEdge::North) => 1,
        Some(ResizeEdge::NorthEast) => 2,
        Some(ResizeEdge::East) => 3,
        Some(ResizeEdge::SouthEast) => 4,
        Some(ResizeEdge::South) => 5,
        Some(ResizeEdge::SouthWest) => 6,
        Some(ResizeEdge::West) => 7,
        None => 8,
    };
    let Ok(window_id) = u32::try_from(xlib_win.window) else {
        return;
    };
    let event = ClientMessageEvent {
        response_type: CLIENT_MESSAGE_EVENT,
        format: 32,
        sequence: 0,
        window: window_id,
        type_: atom_reply.atom,
        data: ClientMessageData::from([
            i32::from(ptr.root_x) as u32,
            i32::from(ptr.root_y) as u32,
            direction,
            1,
            1,
        ]),
    };
    let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
    let _ = conn.send_event(false, root, mask, event);
    let _ = conn.flush();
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
