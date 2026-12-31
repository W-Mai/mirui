//! Shared macOS AppKit helpers for [`WindowChrome::Integrated`], native
//! traffic-light positioning, live window-glass corner radius, and safe
//! `performWindowDragWithEvent:` across `winit` (`WgpuSurface`, `WgpuHost`,
//! `SoftbufferSurface`) and `sdl2` (`SdlSurface`, `SdlGpuSurface`).

use objc2::rc::Retained;
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSEventType, NSView, NSWindow, NSWindowButton, NSWindowStyleMask,
    NSWindowTitleVisibility,
};
use objc2_core_foundation::CGFloat;
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSUserDefaults, ns_string};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::{WindowChrome, WindowChromeInsets};
use crate::types::Fixed;

/// Default logical leading clearance for macOS traffic-light buttons when
/// individual button frames cannot be queried.
pub(crate) const DEFAULT_MACOS_LEADING_INSET: i32 = 78;

/// Default logical window corner radius on modern macOS when `NSThemeFrame`
/// does not report a custom `CALayer.cornerRadius`.
pub(crate) const DEFAULT_MACOS_CORNER_RADIUS: i32 = 10;

/// Horizontal margin added after the rightmost (Zoom) traffic-light button.
const TRAFFIC_LIGHT_TRAILING_GAP: f64 = 12.0;

/// Default horizontal inset of the Close button when custom traffic-light
/// positioning is applied without an explicit `traffic_light_offset`.
const DEFAULT_TRAFFIC_LIGHT_X: f64 = 14.0;

/// Standard horizontal spacing between adjacent macOS traffic-light buttons.
const TRAFFIC_LIGHT_STEP: f64 = 20.0;

/// Bottom breathing margin added when expanding the AppKit titlebar superview
/// to fit traffic lights centered inside a tall (> 28 pt) integrated titlebar.
const SUPERVIEW_BOTTOM_MARGIN: f64 = 4.0;

/// Pure geometry result for macOS traffic-light button placement inside their
/// AppKit titlebar container superview.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TrafficLightLayout {
    pub(crate) origin_x: f64,
    pub(crate) origin_y: f64,
    pub(crate) target_super_h: f64,
}

/// Compute traffic-light origin `(origin_x, origin_y)` and required superview
/// height for both flipped (top-down) and unflipped (bottom-up) AppKit views.
pub(crate) fn compute_traffic_light_layout(
    bar_h: f64,
    btn_h: f64,
    super_h: f64,
    is_flipped: bool,
    explicit_offset: Option<(i16, i16)>,
) -> TrafficLightLayout {
    let btn_h = btn_h.max(12.0);
    let super_h = super_h.max(btn_h);
    let (origin_x, top_y) = match explicit_offset {
        Some((x, y)) => (f64::from(x).max(0.0), f64::from(y).max(0.0)),
        None => (DEFAULT_TRAFFIC_LIGHT_X, ((bar_h - btn_h) * 0.5).max(4.0)),
    };
    let needed_h = top_y + btn_h + SUPERVIEW_BOTTOM_MARGIN;
    let target_super_h = needed_h.max(super_h);
    let origin_y = if is_flipped {
        top_y
    } else {
        (target_super_h - top_y - btn_h).max(0.0)
    };
    TrafficLightLayout {
        origin_x,
        origin_y,
        target_super_h,
    }
}

/// Resolve the owning [`NSWindow`] from any `HasWindowHandle` desktop window
/// (`winit::window::Window` or `sdl2::video::Window`).
pub(crate) fn ns_window_from_handle(handle: &impl HasWindowHandle) -> Option<Retained<NSWindow>> {
    let _mtm = MainThreadMarker::new()?;
    let Ok(window_handle) = handle.window_handle() else {
        return None;
    };
    let RawWindowHandle::AppKit(appkit) = window_handle.as_raw() else {
        return None;
    };
    let view_ptr = appkit.ns_view.as_ptr().cast::<NSView>();
    // SAFETY: `HasWindowHandle` guarantees `ns_view` is a live `NSView` for the
    // duration of this call on the AppKit main thread (`MainThreadMarker` checked).
    let view = unsafe { &*view_ptr };
    view.window()
}

/// Apply [`WindowChrome`] styling onto a live macOS [`NSWindow`].
pub(crate) fn apply_chrome(ns_window: &NSWindow, chrome: WindowChrome) {
    match chrome {
        WindowChrome::Standard => {}
        WindowChrome::Integrated { .. } => {
            let mut mask = ns_window.styleMask();
            mask.insert(NSWindowStyleMask::FullSizeContentView);
            ns_window.setStyleMask(mask);
            ns_window.setTitlebarAppearsTransparent(true);
            ns_window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
            ns_window.setMovableByWindowBackground(false);
            layout_traffic_lights(ns_window, chrome);
        }
        WindowChrome::Borderless => {
            let mut mask = ns_window.styleMask();
            mask.remove(NSWindowStyleMask::Titled);
            ns_window.setStyleMask(mask);
            ns_window.setMovableByWindowBackground(false);
        }
    }
}

/// Reposition the standard macOS traffic-light buttons to center cleanly inside
/// the configured integrated titlebar height (including `WindowChrome::integrated()`'s
/// default 38 pt height and taller custom bars > 28 pt) or explicit `traffic_light_offset`.
///
/// Safe to invoke repeatedly after window resize or exiting native fullscreen,
/// since AppKit resets standard button frames during fullscreen transitions.
pub(crate) fn layout_traffic_lights(ns_window: &NSWindow, chrome: WindowChrome) {
    let WindowChrome::Integrated {
        traffic_light_offset,
        ..
    } = chrome
    else {
        return;
    };
    if is_fullscreen(ns_window) {
        return;
    }

    let Some(close) = ns_window.standardWindowButton(NSWindowButton::CloseButton) else {
        return;
    };
    let Some(mini) = ns_window.standardWindowButton(NSWindowButton::MiniaturizeButton) else {
        return;
    };
    let Some(zoom) = ns_window.standardWindowButton(NSWindowButton::ZoomButton) else {
        return;
    };
    // SAFETY: Standard window buttons belong to AppKit's live titlebar container
    // view on the main thread (caller verified via `MainThreadMarker`).
    let Some(superview) = (unsafe { close.superview() }) else {
        return;
    };

    let btn_h = close.frame().size.height;
    let super_frame = superview.frame();
    let is_flipped = superview.isFlipped();
    let bar_h = f64::from(chrome.effective_titlebar_height());
    let layout = compute_traffic_light_layout(
        bar_h,
        btn_h,
        super_frame.size.height,
        is_flipped,
        traffic_light_offset,
    );

    // Expand the titlebar container view downward from the window top edge when
    // the requested height exceeds AppKit's default 28 pt strip so buttons remain
    // strictly inside their superview bounds and hit-test reliably.
    if layout.target_super_h > super_frame.size.height + 0.5 {
        let delta = layout.target_super_h - super_frame.size.height;
        // SAFETY: `superview` is a live AppKit view on the main thread; querying its
        // optional parent view's `isFlipped` is read-only and nil-checked.
        let parent_flipped = unsafe { superview.superview() }.is_some_and(|p| p.isFlipped());
        let new_origin_y = if parent_flipped {
            super_frame.origin.y
        } else {
            super_frame.origin.y - delta
        };
        superview.setFrame(NSRect::new(
            NSPoint::new(super_frame.origin.x, new_origin_y),
            NSSize::new(super_frame.size.width, layout.target_super_h),
        ));
    }

    let step = {
        let measured = mini.frame().origin.x - close.frame().origin.x;
        if (14.0..=32.0).contains(&measured) {
            measured
        } else {
            TRAFFIC_LIGHT_STEP
        }
    };

    for (idx, btn) in [&close, &mini, &zoom].into_iter().enumerate() {
        let x = layout.origin_x + step * (idx as f64);
        btn.setFrameOrigin(NSPoint::new(x, layout.origin_y));
    }
}

/// Measure live integrated chrome insets for a macOS [`NSWindow`].
pub(crate) fn measure_chrome_insets(
    ns_window: &NSWindow,
    chrome: WindowChrome,
) -> WindowChromeInsets {
    match chrome {
        WindowChrome::Standard | WindowChrome::Borderless => WindowChromeInsets::ZERO,
        WindowChrome::Integrated { .. } => {
            let titlebar_height = Fixed::from_int(i32::from(chrome.effective_titlebar_height()));
            if is_fullscreen(ns_window) {
                return WindowChromeInsets {
                    titlebar_height,
                    leading: Fixed::ZERO,
                    trailing: Fixed::ZERO,
                };
            }
            let leading_px = ns_window
                .standardWindowButton(NSWindowButton::ZoomButton)
                .map(|zoom| {
                    let frame = zoom.frame();
                    let right = frame.origin.x + frame.size.width + TRAFFIC_LIGHT_TRAILING_GAP;
                    if right.is_finite() && right > 0.0 {
                        (right.ceil() as i32).clamp(48, 160)
                    } else {
                        DEFAULT_MACOS_LEADING_INSET
                    }
                })
                .unwrap_or(DEFAULT_MACOS_LEADING_INSET);
            WindowChromeInsets {
                titlebar_height,
                leading: Fixed::from_int(leading_px),
                trailing: Fixed::ZERO,
            }
        }
    }
}

/// Return the live macOS window-glass corner radius in logical pixels for
/// [`super::Surface::screen_radius`] so [`crate::ui::ConcentricRadius`] curves
/// concentrically with the native macOS window frame.
pub(crate) fn window_corner_radius(ns_window: &NSWindow, chrome: WindowChrome) -> Fixed {
    if !matches!(chrome, WindowChrome::Integrated { .. }) || is_fullscreen(ns_window) {
        return Fixed::ZERO;
    }
    // SAFETY: `contentView()` returns an owned `Retained<NSView>` on the main
    // thread; its superview (`NSThemeFrame`) is owned by `ns_window` and kept alive
    // for the duration of this call.
    if let Some(content) = ns_window.contentView()
        && let Some(theme_frame) = unsafe { content.superview() }
    {
        // SAFETY: `NSView.layer` returns a nullable `CALayer*` (`AnyObject*`) and
        // `CALayer.cornerRadius` returns `CGFloat` on the AppKit main thread.
        let layer: *mut objc2::runtime::AnyObject = unsafe { msg_send![&*theme_frame, layer] };
        if !layer.is_null() {
            let radius: CGFloat = unsafe { msg_send![layer, cornerRadius] };
            if (0.5..=64.0).contains(&radius) {
                return Fixed::from_f32(radius as f32);
            }
        }
    }
    Fixed::from_int(DEFAULT_MACOS_CORNER_RADIUS)
}

/// Initiate a native macOS window drag when `NSApp.currentEvent` is an active
/// primary mouse-down or mouse-drag event.
///
/// Checking the current event type prevents AppKit from raising an
/// `NSInternalInconsistencyException` if `start_drag` is called outside a mouse
/// gesture.
pub(crate) fn perform_window_drag(ns_window: &NSWindow) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some(event) = NSApplication::sharedApplication(mtm).currentEvent() else {
        return false;
    };
    if !matches!(
        event.r#type(),
        NSEventType::LeftMouseDown | NSEventType::LeftMouseDragged
    ) {
        return false;
    }
    ns_window.performWindowDragWithEvent(&event);
    true
}

/// Native macOS titlebar double-click preference parsed from `NSUserDefaults`
/// (`AppleActionOnDoubleClick`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TitlebarDoubleClickAction {
    Zoom,
    Minimize,
    None,
}

impl TitlebarDoubleClickAction {
    /// Parse macOS `AppleActionOnDoubleClick` string preference.
    ///
    /// Standard system values are `"Minimize"`, `"Maximize"`, `"Fill"`, and
    /// `"None"`. Missing or unrecognized values fall back to [`Self::Zoom`],
    /// matching AppKit's default behavior.
    pub(crate) fn from_apple_default(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some(v) if v.eq_ignore_ascii_case("minimize") => Self::Minimize,
            Some(v) if v.eq_ignore_ascii_case("none") => Self::None,
            _ => Self::Zoom,
        }
    }
}

/// Dispatch the user's configured macOS titlebar double-click action
/// (`AppleActionOnDoubleClick` in `NSUserDefaults::standardUserDefaults()`).
///
/// Returns `true` when a window action (`performZoom:` or `performMiniaturize:`)
/// was executed, or `false` when the preference is set to `"None"`.
pub(crate) fn perform_titlebar_double_click(ns_window: &NSWindow) -> bool {
    let defaults = NSUserDefaults::standardUserDefaults();
    let pref = defaults
        .stringForKey(ns_string!("AppleActionOnDoubleClick"))
        .map(|s| s.to_string());
    match TitlebarDoubleClickAction::from_apple_default(pref.as_deref()) {
        TitlebarDoubleClickAction::Minimize => {
            ns_window.performMiniaturize(None);
            true
        }
        TitlebarDoubleClickAction::Zoom => {
            ns_window.performZoom(None);
            true
        }
        TitlebarDoubleClickAction::None => false,
    }
}

/// Map an AppKit `NSAppearanceName` string to [`crate::ui::ColorScheme`].
pub(crate) fn color_scheme_from_appearance_name(name: &str) -> Option<crate::ui::ColorScheme> {
    match name {
        "NSAppearanceNameDarkAqua"
        | "NSAppearanceNameVibrantDark"
        | "NSAppearanceNameAccessibilityHighContrastDarkAqua"
        | "NSAppearanceNameAccessibilityHighContrastVibrantDark" => {
            Some(crate::ui::ColorScheme::Dark)
        }
        "NSAppearanceNameAqua"
        | "NSAppearanceNameVibrantLight"
        | "NSAppearanceNameAccessibilityHighContrastAqua"
        | "NSAppearanceNameAccessibilityHighContrastVibrantLight" => {
            Some(crate::ui::ColorScheme::Light)
        }
        _ => None,
    }
}

/// Query the live macOS application appearance (`NSApp.effectiveAppearance`).
#[cfg_attr(not(feature = "sdl"), allow(dead_code))]
pub(crate) fn system_color_scheme() -> Option<crate::ui::ColorScheme> {
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    let effective = app.effectiveAppearance();
    // SAFETY: `NSAppearanceNameDarkAqua` and `NSAppearanceNameAqua` are immutable
    // AppKit extern `NSAppearanceName` constants with static lifetime.
    let (dark_name, light_name) = unsafe { (NSAppearanceNameDarkAqua, NSAppearanceNameAqua) };
    let candidates = NSArray::from_slice(&[dark_name, light_name]);
    let matched = effective.bestMatchFromAppearancesWithNames(&candidates)?;
    color_scheme_from_appearance_name(&matched.to_string())
}

/// Synchronize a macOS [`NSWindow`]'s appearance with the active UI theme.
///
/// `Some(scheme)` locks the window frame to Dark or Light; `None` clears the
/// override so the window inherits the live system appearance.
#[cfg_attr(not(feature = "sdl"), allow(dead_code))]
pub(crate) fn set_window_appearance(ns_window: &NSWindow, scheme: Option<crate::ui::ColorScheme>) {
    let appearance = scheme.and_then(|s| {
        // SAFETY: `NSAppearanceNameDarkAqua` / `NSAppearanceNameAqua` are
        // immutable AppKit extern `NSAppearanceName` constants.
        let name = unsafe {
            match s {
                crate::ui::ColorScheme::Dark => NSAppearanceNameDarkAqua,
                crate::ui::ColorScheme::Light => NSAppearanceNameAqua,
            }
        };
        NSAppearance::appearanceNamed(name)
    });
    ns_window.setAppearance(appearance.as_deref());
}

#[inline]
pub(crate) fn is_fullscreen(ns_window: &NSWindow) -> bool {
    ns_window
        .styleMask()
        .contains(NSWindowStyleMask::FullScreen)
}

#[cfg(test)]
#[path = "../../tests/unit/surface/macos_chrome.rs"]
mod tests;
