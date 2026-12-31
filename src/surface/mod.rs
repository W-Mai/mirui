#[cfg(any(test, all(feature = "web-canvas", target_arch = "wasm32")))]
pub(crate) mod backbuffer_invalidation;
pub mod band;
pub mod brightness;
pub use brightness::{
    BrightnessRamp, cie1931_lightness_to_duty, cie1931_lightness_to_u8,
    cie1931_lightness_to_u8_clamped, cie1931_lightness_to_u16,
};
#[cfg(any(test, all(feature = "linux-drm", target_os = "linux")))]
mod buffer_rotation;
pub mod framebuf;
#[cfg(all(
    any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "windows",
        target_os = "linux"
    ),
    any(feature = "sdl", feature = "wgpu", feature = "softbuffer")
))]
pub(crate) mod host_clipboard;
#[cfg(any(
    test,
    all(any(feature = "linux-fb", feature = "linux-drm"), target_os = "linux"),
    all(feature = "nuttx", target_os = "nuttx"),
))]
pub(crate) mod input_state;
mod keyboard;
#[cfg(all(any(feature = "linux-fb", feature = "linux-drm"), target_os = "linux"))]
pub mod linux;
#[cfg(all(
    target_os = "macos",
    any(feature = "sdl", feature = "wgpu", feature = "softbuffer")
))]
pub(crate) mod macos_chrome;
pub(crate) mod mirror;
#[cfg(all(
    target_os = "macos",
    any(feature = "sdl", feature = "wgpu", feature = "softbuffer")
))]
pub(crate) mod native_menu;
#[cfg(all(feature = "nuttx", target_os = "nuttx"))]
pub mod nuttx;
#[cfg(any(
    test,
    feature = "wgpu",
    feature = "softbuffer",
    all(feature = "web-canvas", target_arch = "wasm32")
))]
mod pointer_slots;
pub(crate) mod scale;
#[cfg(feature = "sdl")]
pub mod sdl;
#[cfg(any(feature = "sdl", feature = "sdl-gpu"))]
pub(crate) mod sdl_events;
#[cfg(feature = "sdl-gpu")]
pub mod sdl_gpu;
#[cfg(any(feature = "sdl", feature = "sdl-gpu"))]
pub(crate) mod sdl_size;
#[cfg(feature = "std")]
pub mod slow;
#[cfg(feature = "softbuffer")]
pub mod softbuffer;
#[cfg(any(
    test,
    feature = "sdl",
    feature = "sdl-gpu",
    all(feature = "web-canvas", target_arch = "wasm32")
))]
mod text_input_range;
pub mod transport;
#[cfg(feature = "tui")]
pub mod tui;
#[cfg(all(
    test,
    any(
        target_os = "macos",
        all(
            target_os = "linux",
            not(any(feature = "sdl", feature = "wgpu", feature = "softbuffer"))
        )
    )
))]
#[path = "host_clipboard/wayland/mod.rs"]
mod wayland_clipboard_contracts;
#[cfg(all(feature = "web-canvas", target_arch = "wasm32"))]
pub mod web_canvas;
#[cfg(any(test, all(feature = "web-canvas", target_arch = "wasm32")))]
mod web_clipboard_format;
#[cfg(any(test, all(feature = "web-canvas", target_arch = "wasm32")))]
mod web_input;
#[cfg(feature = "wgpu")]
pub mod wgpu_surface;
#[cfg(all(feature = "wgpu", any(target_os = "android", target_os = "ios")))]
pub mod wgpu_upload;
#[cfg(all(test, not(target_os = "windows")))]
#[path = "host_clipboard/windows/bitmap.rs"]
mod windows_clipboard_bitmap;
#[cfg(all(test, not(target_os = "windows")))]
#[path = "host_clipboard/windows/files.rs"]
mod windows_clipboard_files;
#[cfg(all(test, not(target_os = "windows")))]
#[path = "host_clipboard/windows/framing.rs"]
mod windows_clipboard_framing;
#[cfg(all(test, not(target_os = "windows")))]
#[path = "host_clipboard/windows/html.rs"]
mod windows_clipboard_html;
#[cfg(all(test, not(target_os = "windows")))]
#[path = "host_clipboard/windows/unicode.rs"]
mod windows_clipboard_unicode;
#[cfg(any(
    feature = "softbuffer",
    all(feature = "wgpu", not(any(target_os = "android", target_os = "ios")))
))]
pub(crate) mod winit_host;
#[cfg(any(
    feature = "softbuffer",
    all(feature = "wgpu", not(any(target_os = "android", target_os = "ios")))
))]
pub use winit_host::{HostTick, HostWaker};
#[cfg(any(feature = "wgpu", feature = "softbuffer"))]
pub(crate) mod winit_input;
#[cfg(all(target_os = "macos", any(feature = "wgpu", feature = "softbuffer")))]
pub(crate) mod winit_macos_ime;
#[cfg(all(
    test,
    any(
        target_os = "macos",
        all(
            target_os = "linux",
            not(any(feature = "sdl", feature = "wgpu", feature = "softbuffer"))
        )
    )
))]
#[path = "host_clipboard/x11/mod.rs"]
mod x11_clipboard_contracts;

use crate::render::texture::Texture;
use crate::types::{Fixed, PhysicalRect, Rect, Viewport};

pub mod builder;
#[cfg(any(
    test,
    all(any(feature = "linux-fb", feature = "linux-drm"), target_os = "linux"),
    all(feature = "nuttx", target_os = "nuttx"),
))]
pub use builder::{DisplayDeviceBuilder, DisplayDeviceOptions};
#[cfg(feature = "std")]
pub use builder::{
    Msaa, MsaaSurfaceBuilder, VsyncSurfaceBuilder, WakeLockSurfaceBuilder, WindowChrome,
    WindowMode, WindowOptions, WindowSurfaceBuilder,
};
pub use builder::{PresentationOptions, PresentationSurfaceBuilder};
pub use scale::{
    PresentFilter, ResolvedPresentation, ScalePolicy, VirtualFit, resolve_presentation,
};
#[cfg(feature = "crossterm")]
pub use tui::crossterm_surface::{CrosstermSurface, CrosstermSurfaceBuilder};
#[cfg(feature = "tui")]
pub use tui::memory::{MemoryTuiSurface, MemoryTuiSurfaceBuilder, NoTuiFlush, TuiFlushHandler};
#[cfg(feature = "tui")]
pub use tui::{
    AmbiguousWidth, Cell, CellGrid, CellMetrics, ResolvedTuiColor, TuiColor, TuiFallback,
    TuiGraphics, TuiOptions, TuiSurfaceBuilder, TuiViewport,
};

mod size_control;
pub use size_control::{
    SurfaceSizeControl, SurfaceSizeError, SurfaceSizeHost, SurfaceSizeRequest, SurfaceSizeState,
};
pub mod rotation;
pub use rotation::{
    DisplayRotation, DisplayRotationControl, DisplayRotationError, DisplayRotationHost,
    DisplayRotationRequest, DisplayRotationSignal, DisplayRotationState,
};
pub mod contour;
pub use contour::DisplayContour;
pub mod power;
pub use power::{PowerControl, PowerError, PowerHost, PowerRequest, PowerState};
#[cfg(feature = "std")]
mod window_control;
#[cfg(feature = "std")]
pub use window_control::{
    MaximizeRequest, ResizeEdge, WindowControl, WindowControlHost, WindowState,
};
#[cfg(feature = "std")]
mod window_mode;
#[cfg(feature = "std")]
pub use window_mode::{
    WindowModeControl, WindowModeError, WindowModeHost, WindowModeRequest, WindowModeState,
};
#[cfg(any(
    feature = "softbuffer",
    all(feature = "wgpu", not(any(target_os = "android", target_os = "ios")))
))]
pub(crate) use window_mode::{
    WinitWindowModeTracker, service_winit_window_mode, winit_window_mode,
};
#[cfg(any(feature = "sdl", feature = "sdl-gpu"))]
pub(crate) use window_mode::{apply_sdl_window_mode, sdl_window_mode};

/// Display information reported by a backend. `width` / `height` are in
/// **logical pixels** — the units user code writes `Dimension::px(…)` in.
/// Physical framebuffer size is `Surface::physical_size()`.
///
/// `pixel_aspect` is the physical width-to-height ratio of one logical unit
/// (`Fixed::ONE` on square-pixel GUI displays; e.g. `~0.5` on `1×1` cell-native
/// terminal surfaces where each character cell is roughly twice as tall as it is wide).
pub struct DisplayInfo {
    pub width: u16,
    pub height: u16,
    pub scale: Fixed,
    pub pixel_aspect: Fixed,
    pub format: crate::render::texture::ColorFormat,
}

/// Viewport used by the frame currently entering layout and rendering.
///
/// Plugins can read this resource from `pre_render` without retaining a
/// surface reference or duplicating platform resize state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderViewport(pub Viewport);

/// Logical padding required to keep UI content clear of system-owned screen areas.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SafeAreaInsets {
    pub top: Fixed,
    pub right: Fixed,
    pub bottom: Fixed,
    pub left: Fixed,
}

#[mirui::native]
impl SafeAreaInsets {
    /// Zero insets on all four edges.
    pub const ZERO: Self = Self {
        top: Fixed::ZERO,
        right: Fixed::ZERO,
        bottom: Fixed::ZERO,
        left: Fixed::ZERO,
    };

    /// Identical inset on all four edges.
    pub const fn uniform(inset: Fixed) -> Self {
        Self {
            top: inset,
            right: inset,
            bottom: inset,
            left: inset,
        }
    }

    /// Maximum-area inscribed safe-area insets for a rounded-rectangle display of size
    /// `(width, height)` and physical corner radius `corner_radius`.
    pub fn inscribed_in(width: Fixed, height: Fixed, corner_radius: Fixed) -> Self {
        DisplayContour::new(width, height, corner_radius).inscribed_safe_area()
    }

    /// Per-edge maximum of two inset rects.
    pub fn max(self, other: Self) -> Self {
        Self {
            top: self.top.max(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
            left: self.left.max(other.left),
        }
    }

    /// Returns `true` when all four edges are zero or negative.
    pub const fn is_zero(&self) -> bool {
        !self.top.is_positive()
            && !self.right.is_positive()
            && !self.bottom.is_positive()
            && !self.left.is_positive()
    }

    #[native(skip)]
    pub(crate) fn clamp_non_negative(self) -> Self {
        Self {
            top: self.top.max(Fixed::ZERO),
            right: self.right.max(Fixed::ZERO),
            bottom: self.bottom.max(Fixed::ZERO),
            left: self.left.max(Fixed::ZERO),
        }
    }
}

/// Reactive safe-area insets published by [`App`][crate::app::App].
///
/// Updates automatically whenever [`Surface::safe_area_insets`] changes so
/// `#[compose]` views can subscribe via `res!(SafeAreaSignal).get()`.
#[mirui::native(opaque, resource)]
#[derive(Clone)]
pub struct SafeAreaSignal(crate::core::reactive::Signal<SafeAreaInsets>);

impl Default for SafeAreaSignal {
    fn default() -> Self {
        Self::new(SafeAreaInsets::default())
    }
}

#[mirui::native]
impl SafeAreaSignal {
    pub(crate) fn new(initial: SafeAreaInsets) -> Self {
        Self(crate::core::reactive::Signal::new(initial))
    }

    /// Read the current safe-area insets and subscribe the active reactive owner.
    pub fn get(&self) -> SafeAreaInsets {
        self.0.get()
    }

    /// Read the current safe-area insets without creating a reactive dependency.
    pub fn get_untracked(&self) -> SafeAreaInsets {
        self.0.get_untracked()
    }

    pub(crate) fn publish(&self, next: SafeAreaInsets) -> bool {
        if self.0.get_untracked() == next {
            return false;
        }
        self.0.set(next);
        true
    }
}

/// Reactive physical display corner radius (in logical pixels) published by [`App`][crate::app::App].
///
/// Updates automatically whenever [`Surface::screen_radius`] changes so
/// `#[compose]` views can subscribe via `res!(ScreenRadiusSignal).get()` and
/// [`ConcentricRadius`][crate::ui::ConcentricRadius] containers curve concentrically
/// with the physical screen glass.
#[mirui::native(opaque, resource)]
#[derive(Clone)]
pub struct ScreenRadiusSignal(crate::core::reactive::Signal<Fixed>);

impl Default for ScreenRadiusSignal {
    fn default() -> Self {
        Self::new(Fixed::ZERO)
    }
}

#[mirui::native]
impl ScreenRadiusSignal {
    pub(crate) fn new(initial: Fixed) -> Self {
        Self(crate::core::reactive::Signal::new(initial.max(Fixed::ZERO)))
    }

    /// Read the current display corner radius in logical pixels and subscribe.
    pub fn get(&self) -> Fixed {
        self.0.get()
    }

    /// Read the current display corner radius without creating a reactive dependency.
    pub fn get_untracked(&self) -> Fixed {
        self.0.get_untracked()
    }

    pub(crate) fn publish(&self, next: Fixed) -> bool {
        let clamped = next.max(Fixed::ZERO);
        if self.0.get_untracked() == clamped {
            return false;
        }
        self.0.set(clamped);
        true
    }
}

/// Reactive physical straight-edge screen glass / bezel occlusion insets (in logical pixels)
/// published by [`App`][crate::app::App].
///
/// Updates automatically whenever [`Surface::screen_insets`] changes so
/// [`FollowContour`][crate::ui::FollowContour] and [`ConcentricRadius`][crate::ui::ConcentricRadius]
/// track the visible glass aperture rather than occluded outer framebuffer pixels.
#[derive(Clone)]
pub struct ScreenInsetsSignal(crate::core::reactive::Signal<SafeAreaInsets>);

impl Default for ScreenInsetsSignal {
    fn default() -> Self {
        Self::new(SafeAreaInsets::ZERO)
    }
}

impl ScreenInsetsSignal {
    pub(crate) fn new(initial: SafeAreaInsets) -> Self {
        Self(crate::core::reactive::Signal::new(
            initial.clamp_non_negative(),
        ))
    }

    /// Read the current physical screen-edge insets in logical pixels and subscribe.
    pub fn get(&self) -> SafeAreaInsets {
        self.0.get()
    }

    /// Read the current physical screen-edge insets without creating a reactive dependency.
    pub fn get_untracked(&self) -> SafeAreaInsets {
        self.0.get_untracked()
    }

    pub(crate) fn publish(&self, next: SafeAreaInsets) -> bool {
        let clamped = next.clamp_non_negative();
        if self.0.get_untracked() == clamped {
            return false;
        }
        self.0.set(clamped);
        true
    }
}

/// Logical insets reserved for integrated desktop window chrome (macOS traffic
/// lights or Windows/Linux caption controls).
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowChromeInsets {
    /// Logical height of the integrated titlebar band (`0` for standard or borderless windows).
    pub titlebar_height: Fixed,
    /// Leading edge reserved for OS window buttons (macOS traffic lights; `0` in fullscreen).
    pub leading: Fixed,
    /// Trailing edge reserved for OS window buttons (Windows/Linux caption buttons; `0` in fullscreen).
    pub trailing: Fixed,
}

#[mirui::native]
impl WindowChromeInsets {
    /// Zero chrome insets (standard system titlebar or borderless window).
    pub const ZERO: Self = Self {
        titlebar_height: Fixed::ZERO,
        leading: Fixed::ZERO,
        trailing: Fixed::ZERO,
    };

    /// Returns `true` when no integrated titlebar height or button insets are active.
    pub const fn is_zero(&self) -> bool {
        !self.titlebar_height.is_positive()
            && !self.leading.is_positive()
            && !self.trailing.is_positive()
    }
}

/// Reactive integrated window-chrome insets published by [`App`][crate::app::App].
///
/// Updates automatically whenever [`Surface::window_chrome_insets`] changes (for
/// example when entering or exiting macOS native fullscreen) so `#[compose]`
/// titlebars can subscribe via `res!(WindowChromeInsetsSignal).get()`.
#[mirui::native(opaque, resource)]
#[derive(Clone)]
pub struct WindowChromeInsetsSignal(crate::core::reactive::Signal<WindowChromeInsets>);

impl Default for WindowChromeInsetsSignal {
    fn default() -> Self {
        Self::new(WindowChromeInsets::ZERO)
    }
}

#[mirui::native]
impl WindowChromeInsetsSignal {
    pub(crate) fn new(initial: WindowChromeInsets) -> Self {
        Self(crate::core::reactive::Signal::new(initial))
    }

    /// Read the current window-chrome insets and subscribe the active reactive owner.
    pub fn get(&self) -> WindowChromeInsets {
        self.0.get()
    }

    /// Read the current window-chrome insets without creating a reactive dependency.
    pub fn get_untracked(&self) -> WindowChromeInsets {
        self.0.get_untracked()
    }

    pub(crate) fn publish(&self, next: WindowChromeInsets) -> bool {
        if self.0.get_untracked() == next {
            return false;
        }
        self.0.set(next);
        true
    }
}

/// Most recent input modality observed by the host or application.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputDeviceKind {
    #[default]
    Unknown,
    Mouse,
    Touch,
    Pen,
    Keyboard,
    Gamepad,
}

/// Host environment and input-modality capabilities injected by [`App::builder`][crate::app::App::builder].
///
/// Surfaces report their static host traits (`headless`, `touch_capable`, `coarse_pointer`),
/// and input delivery updates `last_input` (and sets `touch_capable` when touch arrives)
/// without allocating. For reactive UI prompts that update when input switches between
/// keyboard, mouse, touch, and gamepad, read [`InputDeviceSignal`].
#[mirui::native(resource)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostCapabilities {
    pub headless: bool,
    pub touch_capable: bool,
    pub coarse_pointer: bool,
    pub last_input: InputDeviceKind,
}

/// Reactive last-used input modality published by [`App`][crate::app::App].
///
/// Updates automatically with zero steady-state allocations whenever input
/// switches between mouse, touch, pen, keyboard, and gamepad so `#[compose]`
/// views can subscribe via `res!(InputDeviceSignal).get()`.
#[mirui::native(opaque, resource)]
#[derive(Clone)]
pub struct InputDeviceSignal(crate::core::reactive::Signal<InputDeviceKind>);

impl Default for InputDeviceSignal {
    fn default() -> Self {
        Self::new(InputDeviceKind::Unknown)
    }
}

#[mirui::native]
impl InputDeviceSignal {
    pub(crate) fn new(initial: InputDeviceKind) -> Self {
        Self(crate::core::reactive::Signal::new(initial))
    }

    /// Read the most recent input device kind and subscribe the active reactive owner.
    pub fn get(&self) -> InputDeviceKind {
        self.0.get()
    }

    /// Read the most recent input device kind without creating a reactive dependency.
    pub fn get_untracked(&self) -> InputDeviceKind {
        self.0.get_untracked()
    }

    pub(crate) fn publish(&self, next: InputDeviceKind) -> bool {
        if self.0.get_untracked() == next {
            return false;
        }
        self.0.set(next);
        true
    }
}

/// Update [`HostCapabilities`] and publish to [`InputDeviceSignal`] without allocating.
pub(crate) fn record_input_device(world: &mut crate::ecs::World, modality: InputDeviceKind) {
    if let Some(caps) = world.resource_mut::<HostCapabilities>() {
        caps.last_input = modality;
        if modality == InputDeviceKind::Touch {
            caps.touch_capable = true;
        }
    }
    if let Some(signal) = world.resource::<InputDeviceSignal>() {
        signal.publish(modality);
    }
}

impl DisplayInfo {
    /// Construct display info for a standard square-pixel display (`pixel_aspect = 1.0`).
    #[inline]
    pub const fn new(
        width: u16,
        height: u16,
        scale: Fixed,
        format: crate::render::texture::ColorFormat,
    ) -> Self {
        Self {
            width,
            height,
            scale,
            pixel_aspect: Fixed::ONE,
            format,
        }
    }

    /// Override the physical width-to-height ratio of one logical unit.
    #[inline]
    #[must_use]
    pub const fn with_pixel_aspect(mut self, pixel_aspect: Fixed) -> Self {
        self.pixel_aspect = pixel_aspect;
        self
    }

    /// Positive logical pixel aspect ratio (`width / height`), falling back to `1.0` if non-positive.
    #[inline]
    pub const fn effective_pixel_aspect(&self) -> Fixed {
        if self.pixel_aspect.to_bits() > 0 {
            self.pixel_aspect
        } else {
            Fixed::ONE
        }
    }

    #[inline]
    pub fn viewport(&self) -> Viewport {
        let phys_w = saturating_u16((Fixed::from(self.width) * self.scale).to_int());
        let phys_h = saturating_u16((Fixed::from(self.height) * self.scale).to_int());
        Viewport::new(phys_w, phys_h, self.scale).with_logical_size(self.width, self.height)
    }
}

#[cfg(feature = "std")]
pub use crate::input::event::input::ExternalFile;
pub use crate::input::event::input::{
    InputEvent, KEY_HW_BUTTON_0, KEY_ROTARY_PRESS, PointerButton, PointerKind,
};

/// Cross-platform mouse cursor shape.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorIcon {
    #[default]
    Default,
    Pointer,
    Text,
    ColResize,
    RowResize,
    NwseResize,
    NeswResize,
    Grab,
    Grabbing,
    Crosshair,
    NotAllowed,
}

const _: () = assert!(core::mem::size_of::<CursorIcon>() == 1);

/// Does the backbuffer survive `flush()`?
///
/// CPU raster, Web Canvas, and SDL GPU surfaces with retained targets are [`Persistent`];
/// alternating two-buffer DMA or scanout surfaces are [`DoubleBuffered`] (buffer age 2,
/// repainting the union of the previous and current frame's damage); direct swap-chain
/// surfaces are [`Transient`]. Transient surfaces redraw the entire frame when there is
/// damage, but can remain idle otherwise. Content loss is reported separately by
/// [`Surface::needs_redraw`].
///
/// [`Persistent`]: Self::Persistent
/// [`DoubleBuffered`]: Self::DoubleBuffered
/// [`Transient`]: Self::Transient
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackbufferPersistence {
    Persistent,
    DoubleBuffered,
    Transient,
}

/// How a persistent surface groups damage for painting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RedrawStrategy {
    /// Split sparse regions and combine dense damage according to pixel coverage.
    #[default]
    Adaptive,
    /// Paint one bounding rectangle to avoid repeating scene traversal for fragmented damage.
    BoundingBox,
}

/// Platform backend trait — abstracts display + input.
///
/// Does **not** assume the backend has a CPU-accessible framebuffer;
/// GPU-only backends (SDL GPU, wgpu, VG-Lite, …) implement this trait
/// without `FramebufferAccess`. CPU raster backends additionally
/// implement [`FramebufferAccess`] to expose their framebuffer to
/// `SwRendererFactory`.
pub trait Surface {
    fn display_info(&self) -> DisplayInfo;

    /// Optional cache inspection hook. Surfaces without internal caches leave this empty.
    fn visit_caches(
        &self,
        _visit: &mut dyn FnMut(&'static str, &dyn crate::core::cache::CacheInspect),
    ) {
    }

    /// Optional logical content-size control. Fixed displays do not create a controller.
    fn size_control(&mut self) -> Option<SurfaceSizeControl> {
        None
    }

    /// Current logical display rotation relative to the physical panel.
    fn display_rotation(&self) -> DisplayRotation {
        DisplayRotation::Deg0
    }

    /// Optional runtime display-rotation controller.
    fn rotation_control(&mut self) -> Option<DisplayRotationControl> {
        None
    }

    /// Optional runtime platform power-level controller.
    fn power_control(&mut self) -> Option<PowerControl> {
        None
    }

    /// Directly apply a new [`DisplayRotation`] on surfaces that support
    /// synchronous orientation changes (such as [`framebuf::FramebufSurface`] or
    /// `WebCanvasSurface`). Returns `true` if applied.
    fn set_display_rotation(&mut self, _rotation: DisplayRotation) -> bool {
        false
    }

    /// Optional runtime window-mode control (windowed / borderless fullscreen).
    /// Fixed displays and headless surfaces return `None`.
    #[cfg(feature = "std")]
    fn window_mode_control(&mut self) -> Option<WindowModeControl> {
        None
    }

    /// Optional unified desktop window controller (title, minimize, maximize, close,
    /// drag, resize, and reactive focus/chrome state).
    #[cfg(feature = "std")]
    fn window_control(&mut self) -> Option<WindowControl> {
        None
    }

    /// Current logical insets reserved for integrated desktop window chrome
    /// (`WindowChromeInsets::ZERO` for standard, borderless, or non-desktop surfaces).
    fn window_chrome_insets(&self) -> WindowChromeInsets {
        WindowChromeInsets::ZERO
    }

    /// Service pending host actions that must execute synchronously inside a
    /// platform user-gesture callback (such as browser Fullscreen API requests).
    fn service_user_gesture(&mut self) {}

    /// Current logical safe-area insets.
    ///
    /// When [`Self::screen_radius`] or [`Self::screen_insets`] is non-zero, defaults to
    /// `screen_insets` plus the maximum-area inscribed rectangle of the visible glass
    /// aperture (`(0, 0, 0, 0)` on flat bezel-free displays). Backends with notches,
    /// status bars, or home indicators override this method (typically combining via
    /// [`SafeAreaInsets::max`]).
    fn safe_area_insets(&self) -> SafeAreaInsets {
        let bezel = self.screen_insets().clamp_non_negative();
        let radius = self.screen_radius();
        if !radius.is_positive() {
            return bezel;
        }
        let info = self.display_info();
        let vis_w =
            (Fixed::from_int(i32::from(info.width)) - bezel.left - bezel.right).max(Fixed::ZERO);
        let vis_h =
            (Fixed::from_int(i32::from(info.height)) - bezel.top - bezel.bottom).max(Fixed::ZERO);
        let corner = DisplayContour::new(vis_w, vis_h, radius).inscribed_safe_area();
        SafeAreaInsets {
            top: bezel.top + corner.top,
            right: bezel.right + corner.right,
            bottom: bezel.bottom + corner.bottom,
            left: bezel.left + corner.left,
        }
    }

    /// Logical corner radius of the physical display glass / bezel mask (`0` for rectangular screens).
    fn screen_radius(&self) -> Fixed {
        Fixed::ZERO
    }

    /// Physical straight-edge cover-glass or housing overhang occluding the outer edges
    /// of the active pixel grid (in logical pixels, default zero).
    ///
    /// Unlike partial-edge notches or status bars reported via [`Self::safe_area_insets`],
    /// `screen_insets` shrinks the visible glass aperture on all affected sides before
    /// [`Self::screen_radius`] corners are inscribed, so [`FollowContour`][crate::ui::FollowContour]
    /// and [`ConcentricRadius`][crate::ui::ConcentricRadius] stay strictly inside the visible glass.
    fn screen_insets(&self) -> SafeAreaInsets {
        SafeAreaInsets::ZERO
    }

    /// Host environment and input-modality capabilities reported by this surface.
    fn host_capabilities(&self) -> HostCapabilities {
        HostCapabilities::default()
    }

    /// Host OS, browser, or terminal light/dark color scheme, if detectable.
    ///
    /// Returns `None` on embedded, headless, or platforms without a system
    /// appearance preference (in which case [`ThemeSource::system`] selects dark).
    fn color_scheme(&self) -> Option<crate::ui::ColorScheme> {
        None
    }

    /// Synchronize native OS window chrome appearance with the active UI theme.
    ///
    /// `Some(scheme)` locks native window chrome (titlebar/frame) to match a
    /// fixed dark or light palette; `None` restores native OS inheritance so
    /// system appearance changes keep flowing while following [`ThemeSource::system`].
    fn set_window_theme(&mut self, _scheme: Option<crate::ui::ColorScheme>) {}

    /// Authoritative logical-to-physical mapping for this surface.
    fn viewport(&self) -> Viewport {
        let info = self.display_info();
        let (physical_width, physical_height) = self.physical_size();
        Viewport::new(
            saturating_u16_from_u32(physical_width),
            saturating_u16_from_u32(physical_height),
            info.scale,
        )
        .with_logical_size(info.width, info.height)
    }

    /// Present the given **physical-pixel** region of the backing surface.
    /// `App` is responsible for converting a logical dirty rect to physical
    /// before calling this; driver-side code treats `area` as raw device
    /// coordinates / buffer offsets.
    fn flush(&mut self, area: PhysicalRect) -> Result<(), crate::render::RenderError>;

    /// Prepare a writable target before drawing. Failure leaves the frame unaccepted.
    fn begin_flush(&mut self) -> Result<(), crate::render::RenderError> {
        Ok(())
    }

    /// Called after the frame's last `flush`. Backends with a swap
    /// chain (e.g. SDL `canvas.present()`) commit here so vsync waits
    /// once per frame, not once per `flush(area)`.
    fn end_flush(&mut self) -> Result<(), crate::render::RenderError> {
        Ok(())
    }

    /// Release an unfinished frame without presenting it. Already written pixels are not rolled back.
    fn abort_flush(&mut self) {}

    fn poll_event(&mut self) -> Option<InputEvent>;

    /// Select the native editor session and its logical surface-space caret.
    /// `None` stops native text input. Backends without text input may ignore this.
    fn set_text_input(&mut self, _state: Option<crate::ui::text_input::TextInputState>) {}

    /// Update the active host mouse cursor icon. Backends without a mouse cursor ignore this.
    fn set_cursor(&mut self, _cursor: CursorIcon) {}

    /// Start an owned clipboard write. Pending writes complete through `InputEvent::Clipboard`.
    fn write_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardWrite,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        crate::ui::clipboard::ClipboardDispatch::Complete(
            request.complete(Err(crate::ui::clipboard::ClipboardError::Unsupported)),
        )
    }

    /// Start a clipboard read. Pending reads complete through `InputEvent::Clipboard`.
    fn read_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardRead,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        crate::ui::clipboard::ClipboardDispatch::Complete(
            request.complete(Err(crate::ui::clipboard::ClipboardError::Unsupported)),
        )
    }

    /// Full logical-pixel screen rect.
    fn screen_rect(&self) -> Rect {
        let info = self.display_info();
        Rect::new(0, 0, info.width, info.height)
    }

    /// Physical pixel dimensions of the backing surface. Default derives
    /// from `display_info()`; backends that store physical dims directly
    /// should override to skip the multiply-and-round.
    fn physical_size(&self) -> (u32, u32) {
        let info = self.display_info();
        let pw = (Fixed::from(info.width) * info.scale).to_int().max(0) as u32;
        let ph = (Fixed::from(info.height) * info.scale).to_int().max(0) as u32;
        (pw, ph)
    }

    /// Defaults to [`BackbufferPersistence::Persistent`]; surfaces drawing directly into a swap chain override this with [`BackbufferPersistence::Transient`].
    fn persistence(&self) -> BackbufferPersistence {
        BackbufferPersistence::Persistent
    }

    /// Select how damaged pixels are grouped. Empty frames remain empty under either strategy.
    fn redraw_strategy(&self) -> RedrawStrategy {
        RedrawStrategy::Adaptive
    }

    /// Whether the surface needs newly drawn pixels. Queries do not consume this request; successful `end_flush` acknowledges it. Retained pixels awaiting presentation are maintained by `frame_end` instead.
    fn needs_redraw(&self) -> bool {
        false
    }

    /// Called at the end of every `App::tick`, even on empty frames.
    fn frame_end(&mut self) -> Result<(), crate::render::RenderError> {
        Ok(())
    }

    /// Called when [`crate::app::App::suspend`] transitions the application to suspended.
    /// Surfaces holding exclusive host state (such as raw TTY mode) release it here.
    fn on_suspend(&mut self) {}

    /// Called when [`crate::app::App::resume`] transitions the application back to active.
    /// Exclusive-host surfaces re-acquire host state here; [`crate::app::App`] schedules a full redraw.
    fn on_resume(&mut self) {}

    /// Called whenever [`crate::app::App`] transitions between [`crate::app::power::PowerLevel`] states.
    ///
    /// The default implementation delegates entering `Standby`/`DeepSleep` to [`Self::on_suspend`]
    /// and leaving `Standby`/`DeepSleep` to [`Self::on_resume`].
    fn on_power_level(
        &mut self,
        old: crate::app::power::PowerLevel,
        new: crate::app::power::PowerLevel,
    ) {
        if !old.is_suspended() && new.is_suspended() {
            self.on_suspend();
        } else if old.is_suspended() && !new.is_suspended() {
            self.on_resume();
        }
    }

    /// Default 1 skips dirty mirroring.
    fn buffer_count(&self) -> usize {
        1
    }
}

/// Convert a backend-private physical pixel size to logical via `scale`.
/// Used by the bundled backends' `display_info()` to publish logical
/// dims without touching internal buffers sized in physical pixels.
#[inline]
pub(crate) fn logical_from_physical(phys_w: u16, phys_h: u16, scale: Fixed) -> (u16, u16) {
    if scale <= Fixed::ZERO {
        return (phys_w, phys_h);
    }
    let lw = saturating_u16((Fixed::from(phys_w) / scale).to_int());
    let lh = saturating_u16((Fixed::from(phys_h) / scale).to_int());
    (lw, lh)
}

#[inline]
pub(crate) fn saturating_u16(value: i32) -> u16 {
    value.clamp(0, i32::from(u16::MAX)) as u16
}

#[inline]
pub(crate) const fn saturating_u16_from_u32(value: u32) -> u16 {
    if value > u16::MAX as u32 {
        u16::MAX
    } else {
        value as u16
    }
}

#[cfg(any(test, all(feature = "web-canvas", target_arch = "wasm32")))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CanvasMetrics {
    pub logical_width: u16,
    pub logical_height: u16,
    pub physical_width: u32,
    pub physical_height: u32,
    pub scale: Fixed,
}

#[cfg(any(test, all(feature = "web-canvas", target_arch = "wasm32")))]
pub(crate) fn canvas_metrics(
    display_width: u16,
    display_height: u16,
    device_scale: Fixed,
    logical_size: Option<(u16, u16)>,
) -> CanvasMetrics {
    let display_width = display_width.max(1);
    let display_height = display_height.max(1);
    let device_scale = device_scale.max(Fixed::ONE);
    let (logical_width, logical_height, scale) = match logical_size {
        Some((logical_width, logical_height)) => {
            let logical_width = logical_width.max(1);
            let logical_height = logical_height.max(1);
            let display_scale = (Fixed::from(display_width) / Fixed::from(logical_width))
                .min(Fixed::from(display_height) / Fixed::from(logical_height))
                .max(Fixed::from_ratio(1, 256));
            (logical_width, logical_height, device_scale * display_scale)
        }
        None => (display_width, display_height, device_scale),
    };
    let physical_width = (Fixed::from(logical_width) * scale).round().to_int().max(1) as u32;
    let physical_height = (Fixed::from(logical_height) * scale)
        .round()
        .to_int()
        .max(1) as u32;
    CanvasMetrics {
        logical_width,
        logical_height,
        physical_width,
        physical_height,
        scale,
    }
}

#[cfg(any(test, all(feature = "web-canvas", target_arch = "wasm32")))]
pub(crate) fn canvas_axis_coordinate(
    display_coordinate: Fixed,
    display_extent: Fixed,
    logical_extent: u16,
) -> Fixed {
    if display_extent == Fixed::from(logical_extent) {
        return display_coordinate;
    }
    (crate::types::Fixed64::from_fixed(display_coordinate)
        * crate::types::Fixed64::from_int(i64::from(logical_extent))
        / crate::types::Fixed64::from_fixed(display_extent.max(Fixed::ONE)))
    .to_fixed()
}

/// Shared compact display metadata reused by framebuffer and band surfaces.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SurfaceMeta {
    pub(crate) scale: Fixed,
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) format: crate::render::texture::ColorFormat,
    pub(crate) redraw_strategy: RedrawStrategy,
    pub(crate) headless: bool,
    pub(crate) persistence: BackbufferPersistence,
}

const _: () = assert!(core::mem::size_of::<SurfaceMeta>() == 12);

impl SurfaceMeta {
    #[inline]
    pub(crate) const fn new(
        width: u16,
        height: u16,
        format: crate::render::texture::ColorFormat,
        persistence: BackbufferPersistence,
    ) -> Self {
        Self {
            scale: Fixed::ONE,
            width,
            height,
            format,
            redraw_strategy: RedrawStrategy::Adaptive,
            headless: false,
            persistence,
        }
    }

    #[inline]
    pub(crate) fn normalized(mut self) -> Self {
        if self.scale <= Fixed::ZERO {
            self.scale = Fixed::ONE;
        }
        self
    }

    #[inline]
    pub(crate) fn display_info(&self) -> DisplayInfo {
        let (lw, lh) = logical_from_physical(self.width, self.height, self.scale);
        DisplayInfo::new(lw, lh, self.scale, self.format)
    }

    #[inline]
    pub(crate) const fn physical_size(&self) -> (u32, u32) {
        (self.width as u32, self.height as u32)
    }

    #[inline]
    pub(crate) const fn host_capabilities(&self) -> HostCapabilities {
        HostCapabilities {
            headless: self.headless,
            touch_capable: false,
            coarse_pointer: false,
            last_input: InputDeviceKind::Unknown,
        }
    }

    #[inline]
    pub(crate) fn frame_bytes(&self) -> usize {
        usize::from(self.width) * usize::from(self.height) * self.format.bytes_per_pixel()
    }
}

/// A [`Surface`] that exposes a CPU-accessible framebuffer as a [`Texture`].
///
/// `SwRendererFactory` blanket-implements `RendererFactory` for any
/// backend satisfying this trait. GPU backends should not implement it —
/// their factories access GPU resources through backend-specific
/// methods instead.
pub trait FramebufferAccess: Surface {
    fn framebuffer(&mut self) -> Texture<'_>;

    /// Fallible variant of [`Self::framebuffer`] used by framework render paths
    /// so surfaces backed by asynchronous transfers can propagate hardware or
    /// buffer errors instead of panicking.
    fn try_framebuffer(&mut self) -> Result<Texture<'_>, crate::render::RenderError> {
        Ok(self.framebuffer())
    }

    /// Whether [`Self::try_framebuffer_with_prev`] can currently expose a
    /// read-only view of the immediately preceding presented frame (`N - 1`)
    /// alongside the writable drawing framebuffer (`N`).
    fn has_prev_framebuffer(&self) -> bool {
        false
    }

    /// Fallibly borrow the writable drawing framebuffer together with an
    /// optional read-only view of the immediately preceding presented frame
    /// (`N - 1`) when [`BackbufferPersistence::DoubleBuffered`] holds both
    /// slots concurrently.
    fn try_framebuffer_with_prev(
        &mut self,
    ) -> Result<(Texture<'_>, Option<Texture<'_>>), crate::render::RenderError> {
        Ok((self.try_framebuffer()?, None))
    }

    /// The completed drawing buffer comes first, followed by writable mirror targets. Called after `end_flush`; a surface must not expose a pending or scanned buffer as a mirror destination.
    fn all_buffers(&mut self) -> alloc::vec::Vec<Texture<'_>> {
        alloc::vec![self.framebuffer()]
    }
}

/// Writable pixel strip acquired from a [`BandAccess`] surface for one band.
#[non_exhaustive]
pub struct BandBuffer<'a> {
    pub slot: usize,
    pub area: PhysicalRect,
    pub format: crate::render::texture::ColorFormat,
    pub pixels: &'a mut [u8],
}

impl<'a> BandBuffer<'a> {
    /// Construct a [`BandBuffer`] describing a tightly packed physical strip.
    #[inline]
    pub fn new(
        slot: usize,
        area: PhysicalRect,
        format: crate::render::texture::ColorFormat,
        pixels: &'a mut [u8],
    ) -> Self {
        Self {
            slot,
            area,
            format,
            pixels,
        }
    }

    /// Consume this handle and return the tightly packed mutable pixel slice.
    #[inline]
    pub fn into_pixels_mut(self) -> &'a mut [u8] {
        self.pixels
    }

    /// Wrap this strip's tightly packed pixel storage as a [`Texture`].
    #[inline]
    pub fn into_texture(self) -> Result<Texture<'a>, crate::render::RenderError> {
        Texture::new(
            self.pixels,
            self.area.width(),
            self.area.height(),
            self.format,
        )
    }
}

/// A [`Surface`] that renders into a bounded reusable pixel strip instead of
/// retaining a full-screen CPU framebuffer.
///
/// For each dirty region, the renderer partitions the physical area into
/// disjoint strips of at most [`Self::band_capacity_pixels`] pixels, acquires
/// a writable strip with [`Self::acquire_band`], renders into it, and submits
/// it for display transfer with [`Self::submit_band`].
pub trait BandAccess: Surface {
    /// Maximum number of pixels that fit in a single acquired strip buffer (`>= 1`).
    fn band_capacity_pixels(&self) -> usize;

    /// Acquire a tightly packed writable strip buffer covering `area`.
    fn acquire_band(
        &mut self,
        area: PhysicalRect,
    ) -> Result<BandBuffer<'_>, crate::render::RenderError>;

    /// Submit the previously acquired strip buffer `slot` covering `area`.
    fn submit_band(
        &mut self,
        slot: usize,
        area: PhysicalRect,
    ) -> Result<(), crate::render::RenderError>;
}

#[cfg(test)]
#[path = "../../tests/unit/surface/tests.rs"]
mod tests;
