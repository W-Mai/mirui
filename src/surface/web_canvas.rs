//! `web-canvas` Surface — wraps a DOM `<canvas>` and bridges
//! pointer / wheel / keyboard events into mirui's
//! `InputEvent` queue.

#![cfg(target_arch = "wasm32")]

use alloc::collections::VecDeque;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{
    CanvasRenderingContext2d, DragEvent, EventTarget, HtmlCanvasElement, KeyboardEvent,
    PointerEvent, WheelEvent,
};

use super::backbuffer_invalidation::BackbufferInvalidation;
use super::web_input::KeyboardSource;
use super::{
    BackbufferPersistence, CursorIcon, DisplayInfo, DisplayRotation, ExternalFile,
    HostCapabilities, InputDeviceKind, InputEvent, PointerKind, PresentFilter, PresentationOptions,
    PresentationSurfaceBuilder, ResolvedPresentation, SafeAreaInsets, ScalePolicy, Surface,
    VirtualFit, resolve_presentation,
};
use crate::render::ProjectiveFallback;
use crate::render::factory::{DefaultRenderer, ProjectiveFallbackSurface};
use crate::render::texture::ColorFormat;
pub use crate::render::web_canvas::WebCanvasRendererFactory;
use crate::types::Fixed;

mod clipboard;
mod text_input;
use text_input::{DomFocus, NativeTextInput};

type EventQueue = Rc<RefCell<VecDeque<InputEvent>>>;
type LogicalSize = Rc<Cell<Option<(u16, u16)>>>;
type SharedPresentation = Rc<Cell<PresentationState>>;
type InFlightWindowMode = Rc<Cell<Option<super::WindowModeRequest>>>;
type WindowModeOutcome = Rc<
    Cell<
        Option<(
            super::WindowModeRequest,
            Result<super::WindowMode, super::WindowModeError>,
        )>,
    >,
>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PresentationState {
    pub options: PresentationOptions,
    pub resolved: ResolvedPresentation,
}

/// Owned by the surface so `Drop` runs `removeEventListener`.
struct Listener {
    target: EventTarget,
    event: String,
    closure: Closure<dyn FnMut(JsValue)>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.target.remove_event_listener_with_callback(
            &self.event,
            self.closure.as_ref().unchecked_ref(),
        );
    }
}

/// Failure to acquire a 2D rendering context for a DOM `<canvas>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebCanvasError {
    /// `canvas.getContext("2d")` threw a JS exception or returned `null`.
    ContextUnavailable,
    /// `canvas.getContext("2d")` returned a non-2D context object.
    InvalidContext,
}

impl core::fmt::Display for WebCanvasError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ContextUnavailable => f.write_str("canvas 2D context is unavailable"),
            Self::InvalidContext => {
                f.write_str("canvas getContext('2d') returned a non-2D context")
            }
        }
    }
}

impl core::error::Error for WebCanvasError {}

/// Chainable builder for [`WebCanvasSurface`].
#[must_use]
pub struct WebCanvasSurfaceBuilder {
    canvas: HtmlCanvasElement,
    logical_size: Option<(u16, u16)>,
    presentation: PresentationOptions,
    prevent_context_menu: bool,
    capture_navigation_keys: bool,
}

impl PresentationSurfaceBuilder for WebCanvasSurfaceBuilder {
    fn presentation_options_mut(&mut self) -> &mut PresentationOptions {
        &mut self.presentation
    }
}

impl WebCanvasSurfaceBuilder {
    /// Fix the logical viewport dimensions instead of tracking CSS layout size.
    pub const fn logical_size(mut self, width: u16, height: u16) -> Self {
        self.logical_size = Some((width, height));
        self
    }

    /// Prevent the browser context menu (`contextmenu`) and auxiliary middle/right-click
    /// default browser actions (`auxclick`) on the canvas.
    pub const fn prevent_context_menu(mut self, enabled: bool) -> Self {
        self.prevent_context_menu = enabled;
        self
    }

    /// Prevent default browser scrolling and focus navigation for `Tab`, `Space`,
    /// arrow keys, `PageUp`/`PageDown`, `Home`/`End`, and `Alt+Enter` while the
    /// canvas owns keyboard focus (does not interfere with active text inputs).
    pub const fn capture_navigation_keys(mut self, enabled: bool) -> Self {
        self.capture_navigation_keys = enabled;
        self
    }

    /// Initialize the 2D canvas context and attach DOM input listeners.
    pub fn build(self) -> Result<WebCanvasSurface, WebCanvasError> {
        let logical_size = Rc::new(Cell::new(self.logical_size));
        apply_canvas_presentation_css(&self.canvas, self.presentation);
        let (resolved, _) = sync_canvas_size(
            &self.canvas,
            logical_size.get(),
            None,
            self.presentation.scale_policy,
        );
        let raw_ctx = self
            .canvas
            .get_context("2d")
            .map_err(|_| WebCanvasError::ContextUnavailable)?
            .ok_or(WebCanvasError::ContextUnavailable)?;
        let ctx = raw_ctx
            .dyn_into::<CanvasRenderingContext2d>()
            .map_err(|_| WebCanvasError::InvalidContext)?;
        ctx.set_image_smoothing_enabled(self.presentation.present_filter == PresentFilter::Linear);

        let presentation = Rc::new(Cell::new(PresentationState {
            options: self.presentation,
            resolved,
        }));
        let event_queue: EventQueue = Rc::new(RefCell::new(VecDeque::new()));
        let in_flight_window_mode: InFlightWindowMode = Rc::new(Cell::new(None));
        let window_mode_outcome: WindowModeOutcome = Rc::new(Cell::new(None));
        let text_input =
            NativeTextInput::new(&self.canvas, &event_queue, &logical_size, &presentation);
        let listeners = attach_listeners(
            &self.canvas,
            &event_queue,
            &logical_size,
            &presentation,
            &text_input.focus,
            &in_flight_window_mode,
            &window_mode_outcome,
            self.prevent_context_menu,
            self.capture_navigation_keys,
        );

        let geometry = (
            resolved.logical_width,
            resolved.logical_height,
            resolved.scale,
        );
        let safe_area = SafeAreaProbe::new(&self.canvas);
        safe_area.refresh(&self.canvas, resolved);

        Ok(WebCanvasSurface {
            size_host: None,
            window_mode_host: None,
            in_flight_window_mode,
            window_mode_outcome,
            pending_size: None,
            size_sequence: 0,
            canvas: self.canvas,
            ctx,
            backbuffer: BackbufferInvalidation::new(geometry),
            safe_area,
            safe_area_override: Cell::new(None),
            scale_override: Cell::new(None),
            rotation: Cell::new(DisplayRotation::Deg0),
            event_queue,
            logical_size,
            presentation,
            _listeners: listeners,
            text_input,
            cursor: CursorIcon::Default,
        })
    }
}

/// Cached CSS `env(safe-area-inset-*)` reader backed by a single hidden probe element.
///
/// Refreshed only when canvas geometry or DPR changes so `safe_area_insets()` performs
/// zero DOM queries or layout reflows during steady-state frames.
struct SafeAreaProbe {
    element: Option<web_sys::HtmlElement>,
    cached: Cell<SafeAreaInsets>,
    last_resolved: Cell<Option<ResolvedPresentation>>,
}

impl SafeAreaProbe {
    fn new(canvas: &HtmlCanvasElement) -> Self {
        let element = canvas
            .owner_document()
            .and_then(|doc| {
                let body = doc.body()?;
                let el = doc.create_element("div").ok()?;
                let _ = el.set_attribute(
                    "style",
                    "position:fixed;top:0;left:0;width:0;height:0;visibility:hidden;pointer-events:none;padding-top:env(safe-area-inset-top,0px);padding-right:env(safe-area-inset-right,0px);padding-bottom:env(safe-area-inset-bottom,0px);padding-left:env(safe-area-inset-left,0px);",
                );
                body.append_child(&el).ok()?;
                el.dyn_into::<web_sys::HtmlElement>().ok()
            });
        Self {
            element,
            cached: Cell::new(SafeAreaInsets::default()),
            last_resolved: Cell::new(None),
        }
    }

    fn refresh(&self, canvas: &HtmlCanvasElement, resolved: ResolvedPresentation) {
        self.last_resolved.set(Some(resolved));
        let Some(el) = self.element.as_ref() else {
            return;
        };
        let Some(window) = web_sys::window() else {
            return;
        };
        let Ok(Some(style)) = window.get_computed_style(el) else {
            return;
        };
        let parse_px = |prop: &str| -> f32 {
            style
                .get_property_value(prop)
                .ok()
                .and_then(|raw| {
                    raw.trim()
                        .strip_suffix("px")
                        .and_then(|n| n.parse::<f32>().ok())
                })
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(0.0)
        };
        let raw = SafeAreaInsets {
            top: Fixed::from_f32(parse_px("padding-top")),
            right: Fixed::from_f32(parse_px("padding-right")),
            bottom: Fixed::from_f32(parse_px("padding-bottom")),
            left: Fixed::from_f32(parse_px("padding-left")),
        };
        let rect = canvas.get_bounding_client_rect();
        let cw = Fixed::from_f32(rect.width() as f32);
        let ch = Fixed::from_f32(rect.height() as f32);
        let host_size = if cw.is_positive() && ch.is_positive() {
            (cw, ch)
        } else {
            let (lw, lh) = canvas_layout_size(canvas);
            (Fixed::from(lw), Fixed::from(lh))
        };
        self.cached.set(resolved.map_host_safe_area(raw, host_size));
    }

    fn sync_if_changed(
        &self,
        canvas: &HtmlCanvasElement,
        reset: bool,
        resolved: ResolvedPresentation,
    ) {
        if reset || self.last_resolved.get() != Some(resolved) {
            self.refresh(canvas, resolved);
        }
    }
}

impl Drop for SafeAreaProbe {
    fn drop(&mut self) {
        if let Some(el) = self.element.take() {
            el.remove();
        }
    }
}

/// The backing store tracks the logical viewport, device scale, and optional
/// uniform CSS display scale.
pub struct WebCanvasSurface {
    size_host: Option<super::SurfaceSizeHost>,
    window_mode_host: Option<super::WindowModeHost>,
    in_flight_window_mode: InFlightWindowMode,
    window_mode_outcome: WindowModeOutcome,
    pending_size: Option<(super::SurfaceSizeRequest, u64)>,
    size_sequence: u64,
    canvas: HtmlCanvasElement,
    ctx: CanvasRenderingContext2d,
    backbuffer: BackbufferInvalidation,
    safe_area: SafeAreaProbe,
    safe_area_override: Cell<Option<SafeAreaInsets>>,
    scale_override: Cell<Option<Fixed>>,
    rotation: Cell<DisplayRotation>,
    event_queue: EventQueue,
    logical_size: LogicalSize,
    presentation: SharedPresentation,
    _listeners: Vec<Listener>,
    text_input: NativeTextInput,
    cursor: CursorIcon,
}

impl WebCanvasSurface {
    /// `canvas` must already be in the DOM with its CSS size set —
    /// mirui only owns the backing store and the 2D context state.
    pub fn new(canvas: HtmlCanvasElement) -> Result<Self, WebCanvasError> {
        Self::builder(canvas).build()
    }

    /// Create a chainable builder for configuring a DOM `<canvas>` surface.
    pub fn builder(canvas: HtmlCanvasElement) -> WebCanvasSurfaceBuilder {
        WebCanvasSurfaceBuilder {
            canvas,
            logical_size: None,
            presentation: PresentationOptions::default(),
            prevent_context_menu: false,
            capture_navigation_keys: false,
        }
    }

    /// Returns the underlying 2D canvas context.
    pub fn ctx(&self) -> &CanvasRenderingContext2d {
        &self.ctx
    }

    pub fn canvas(&self) -> &HtmlCanvasElement {
        &self.canvas
    }

    pub fn set_logical_size(&self, size: Option<(u16, u16)>) {
        self.logical_size.set(size);
    }

    /// Override reported safe-area insets (e.g. when simulating a connected
    /// hardware device in Studio). Pass `None` to resume CSS `env(safe-area-inset-*)`.
    pub fn set_safe_area_override(&self, insets: Option<SafeAreaInsets>) {
        self.safe_area_override.set(insets);
    }

    /// Override the physical display scale factor instead of following browser DPR
    /// (e.g. `Fixed::ONE` for a 1x MCU panel or `Fixed::from_int(2)` for a 2x HiDPI
    /// panel). Pass `None` to resume following `window.devicePixelRatio`.
    pub fn set_scale_override(&self, scale: Option<Fixed>) {
        self.scale_override
            .set(scale.filter(|value| *value > Fixed::ZERO));
    }

    /// Update the presentation scaling policy at runtime.
    pub fn set_scale_policy(&self, policy: ScalePolicy) {
        let mut state = self.presentation.get();
        if state.options.scale_policy == policy {
            return;
        }
        state.options.scale_policy = policy;
        self.presentation.set(state);
        apply_canvas_presentation_css(&self.canvas, state.options);
    }

    /// Update the resampling filter used by CSS compositing and 2D context blits.
    pub fn set_present_filter(&self, filter: PresentFilter) {
        let mut state = self.presentation.get();
        if state.options.present_filter == filter {
            return;
        }
        state.options.present_filter = filter;
        self.presentation.set(state);
        apply_canvas_presentation_css(&self.canvas, state.options);
        self.ctx
            .set_image_smoothing_enabled(filter == PresentFilter::Linear);
    }

    /// Retire a document host's size controls before replacing its application.
    pub fn reset_size_control(&mut self) {
        self.size_host = None;
        self.pending_size = None;
        let _ = self.canvas.remove_attribute("data-mirui-size-result");
        let _ = self.canvas.remove_attribute("data-mirui-size-request");
    }

    fn service_size_request(&mut self) {
        let Some(host) = &self.size_host else {
            return;
        };
        let info = self.display_info();
        host.observe_size(info.width, info.height);
        if let Some((request, sequence)) = self.pending_size {
            if let Some(result) = self.canvas.get_attribute("data-mirui-size-result") {
                let Some((id, result)) = result.split_once(':') else {
                    return;
                };
                if id.parse::<u64>().ok() != Some(sequence) {
                    return;
                }
                self.pending_size = None;
                let result = if result == "ok" {
                    Ok((info.width, info.height))
                } else {
                    Err(super::SurfaceSizeError::Restricted)
                };
                host.complete(request, result);
            } else {
                return;
            }
        }
        let Some(request) = host.take_request() else {
            return;
        };
        let size = request.size();
        self.size_sequence = self.size_sequence.wrapping_add(1);
        let sequence = self.size_sequence;
        let result = self
            .canvas
            .remove_attribute("data-mirui-size-result")
            .and_then(|_| {
                self.canvas.set_attribute(
                    "data-mirui-size-request",
                    &alloc::format!("{sequence},{},{}", size.0, size.1),
                )
            })
            .and_then(|_| web_sys::Event::new("mirui-size-request"))
            .and_then(|event| self.canvas.dispatch_event(&event));
        if result.is_err() {
            host.complete(request, Err(super::SurfaceSizeError::Backend));
        } else {
            if let Some(result) = self.canvas.get_attribute("data-mirui-size-result")
                && let Some((id, result)) = result.split_once(':')
                && id.parse::<u64>().ok() == Some(sequence)
            {
                let info = self.display_info();
                let result = if result == "ok" {
                    Ok((info.width, info.height))
                } else {
                    Err(super::SurfaceSizeError::Restricted)
                };
                host.complete(request, result);
            } else {
                self.pending_size = Some((request, sequence));
            }
        }
    }

    fn observed_window_mode(canvas: &HtmlCanvasElement) -> super::WindowMode {
        let canvas_el: &web_sys::Element = canvas.as_ref();
        let is_fs = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.fullscreen_element())
            .is_some_and(|el| &el == canvas_el);
        if is_fs {
            super::WindowMode::FullscreenDesktop
        } else {
            super::WindowMode::Windowed
        }
    }

    fn service_window_mode(&self, allow_enter_fullscreen: bool) {
        let Some(host) = &self.window_mode_host else {
            return;
        };
        if let Some((request, result)) = self.window_mode_outcome.take() {
            if self.in_flight_window_mode.get() == Some(request) {
                self.in_flight_window_mode.set(None);
            }
            host.complete(request, result);
        }
        let observed = Self::observed_window_mode(&self.canvas);
        if let Some(req) = self.in_flight_window_mode.get()
            && req.mode() == observed
        {
            self.in_flight_window_mode.set(None);
            host.complete(req, Ok(observed));
        }
        host.observe_mode(observed);

        let request = if allow_enter_fullscreen {
            host.take_request()
        } else {
            host.take_request_if(|mode| mode == super::WindowMode::Windowed)
        };
        let Some(request) = request else {
            return;
        };
        match request.mode() {
            super::WindowMode::FullscreenDesktop => {
                if observed == super::WindowMode::FullscreenDesktop {
                    self.in_flight_window_mode.set(None);
                    host.complete(request, Ok(super::WindowMode::FullscreenDesktop));
                    return;
                }
                match invoke_fullscreen_method(self.canvas.as_ref(), "requestFullscreen") {
                    Ok(promise) => self.track_window_mode_promise(host, request, promise),
                    Err(error) => {
                        self.in_flight_window_mode.set(None);
                        host.complete(request, Err(error));
                    }
                }
            }
            super::WindowMode::Windowed => {
                let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
                    self.in_flight_window_mode.set(None);
                    host.complete(request, Err(super::WindowModeError::Unavailable));
                    return;
                };
                if observed == super::WindowMode::Windowed {
                    self.in_flight_window_mode.set(None);
                    host.complete(request, Ok(super::WindowMode::Windowed));
                    return;
                }
                match invoke_fullscreen_method(doc.as_ref(), "exitFullscreen") {
                    Ok(promise) => self.track_window_mode_promise(host, request, promise),
                    Err(error) => {
                        self.in_flight_window_mode.set(None);
                        host.complete(request, Err(error));
                    }
                }
            }
        }
    }

    fn track_window_mode_promise(
        &self,
        host: &super::WindowModeHost,
        request: super::WindowModeRequest,
        promise: Option<js_sys::Promise>,
    ) {
        self.in_flight_window_mode.set(Some(request));
        let Some(promise) = promise else {
            return;
        };
        let in_flight = self.in_flight_window_mode.clone();
        let outcome = self.window_mode_outcome.clone();
        let canvas = self.canvas.clone();
        let control = host.control();
        wasm_bindgen_futures::spawn_local(async move {
            let awaited = wasm_bindgen_futures::JsFuture::from(promise).await;
            if in_flight.get() == Some(request) {
                let result = match awaited {
                    Ok(_) => Ok(Self::observed_window_mode(&canvas)),
                    Err(_) => Err(super::WindowModeError::Backend),
                };
                in_flight.set(None);
                outcome.set(Some((request, result)));
            } else if in_flight.get().is_none()
                && awaited.is_ok()
                && request.mode() == super::WindowMode::FullscreenDesktop
                && Self::observed_window_mode(&canvas) == super::WindowMode::FullscreenDesktop
            {
                let state = control.state_untracked();
                let desired = state.requested.unwrap_or(state.actual);
                if desired == super::WindowMode::Windowed
                    && let Some(doc) = web_sys::window().and_then(|w| w.document())
                {
                    let _ = invoke_fullscreen_method(doc.as_ref(), "exitFullscreen");
                }
            }
        });
    }
}

impl DefaultRenderer for WebCanvasSurface {
    type Factory = WebCanvasRendererFactory<alloc::boxed::Box<[u8]>>;

    fn default_renderer(&self) -> Self::Factory {
        WebCanvasRendererFactory::new()
    }
}

impl ProjectiveFallbackSurface for WebCanvasSurface {
    type FallbackFactory<S>
        = WebCanvasRendererFactory<S>
    where
        S: AsRef<[u8]> + AsMut<[u8]>;

    fn projective_fallback_renderer<S: AsRef<[u8]> + AsMut<[u8]>>(
        &self,
        fallback: ProjectiveFallback<S>,
    ) -> Self::FallbackFactory<S> {
        WebCanvasRendererFactory::new().projective_fallback(fallback)
    }
}

impl Surface for WebCanvasSurface {
    fn size_control(&mut self) -> Option<super::SurfaceSizeControl> {
        if self.canvas.get_attribute("data-mirui-size-host").as_deref() != Some("true") {
            return None;
        }
        let info = self.display_info();
        Some(
            self.size_host
                .get_or_insert_with(|| super::SurfaceSizeHost::new(info.width, info.height))
                .control(),
        )
    }

    fn window_mode_control(&mut self) -> Option<super::WindowModeControl> {
        let initial = Self::observed_window_mode(&self.canvas);
        Some(
            self.window_mode_host
                .get_or_insert_with(|| super::WindowModeHost::new(initial))
                .control(),
        )
    }

    fn service_user_gesture(&mut self) {
        self.service_window_mode(true);
    }
    fn display_info(&self) -> DisplayInfo {
        // Re-sync each query so window resizes / OS zoom are picked up
        // without a dedicated `resize` listener.
        let mut state = self.presentation.get();
        let (resolved, reset) = sync_canvas_size(
            &self.canvas,
            self.logical_size.get(),
            self.scale_override.get(),
            state.options.scale_policy,
        );
        if state.resolved != resolved {
            state.resolved = resolved;
            self.presentation.set(state);
        }
        if reset {
            self.ctx
                .set_image_smoothing_enabled(state.options.present_filter == PresentFilter::Linear);
        }
        let geometry = (
            resolved.logical_width,
            resolved.logical_height,
            resolved.scale,
        );
        self.backbuffer.observe(geometry, reset);
        self.safe_area
            .sync_if_changed(&self.canvas, reset, resolved);
        DisplayInfo::new(
            resolved.logical_width,
            resolved.logical_height,
            resolved.scale,
            ColorFormat::RGBA8888,
        )
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        if let Some(override_insets) = self.safe_area_override.get() {
            // Explicit host/device overrides (e.g. live hardware Welcome / DisplayChanged)
            // already arrive in post-rotation logical coordinates.
            return override_insets;
        }
        self.rotation
            .get()
            .rotate_safe_area(self.safe_area.cached.get())
    }

    fn display_rotation(&self) -> DisplayRotation {
        self.rotation.get()
    }

    fn set_display_rotation(&mut self, rotation: DisplayRotation) -> bool {
        let prev = self.rotation.get();
        if prev != rotation {
            if prev.is_transposed() != rotation.is_transposed()
                && let Some((w, h)) = self.logical_size.get()
            {
                self.logical_size.set(Some((h, w)));
            }
            self.rotation.set(rotation);
        }
        true
    }

    fn host_capabilities(&self) -> HostCapabilities {
        let Some(window) = web_sys::window() else {
            return HostCapabilities::default();
        };
        let touch_capable = window.navigator().max_touch_points() > 0;
        let coarse_pointer = window
            .match_media("(pointer: coarse)")
            .ok()
            .flatten()
            .is_some_and(|query| query.matches());
        HostCapabilities {
            headless: false,
            touch_capable,
            coarse_pointer,
            last_input: InputDeviceKind::Unknown,
        }
    }

    fn color_scheme(&self) -> Option<crate::ui::ColorScheme> {
        let window = web_sys::window()?;
        if window
            .match_media("(prefers-color-scheme: dark)")
            .ok()
            .flatten()
            .is_some_and(|query| query.matches())
        {
            return Some(crate::ui::ColorScheme::Dark);
        }
        if window
            .match_media("(prefers-color-scheme: light)")
            .ok()
            .flatten()
            .is_some_and(|query| query.matches())
        {
            return Some(crate::ui::ColorScheme::Light);
        }
        None
    }

    fn flush(
        &mut self,
        _area: crate::types::PhysicalRect,
    ) -> Result<(), crate::render::RenderError> {
        Ok(())
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.service_size_request();
        self.service_window_mode(false);
        self.event_queue.borrow_mut().pop_front()
    }

    fn frame_end(&mut self) -> Result<(), crate::render::RenderError> {
        self.service_window_mode(false);
        Ok(())
    }

    fn set_text_input(&mut self, state: Option<crate::ui::text_input::TextInputState>) {
        self.text_input.set(state);
    }

    fn set_cursor(&mut self, cursor: CursorIcon) {
        if self.cursor == cursor {
            return;
        }
        self.cursor = cursor;
        let css = match cursor {
            CursorIcon::Default => "default",
            CursorIcon::Pointer => "pointer",
            CursorIcon::Text => "text",
            CursorIcon::ColResize => "col-resize",
            CursorIcon::RowResize => "row-resize",
            CursorIcon::NwseResize => "nwse-resize",
            CursorIcon::NeswResize => "nesw-resize",
            CursorIcon::Grab => "grab",
            CursorIcon::Grabbing => "grabbing",
            CursorIcon::Crosshair => "crosshair",
            CursorIcon::NotAllowed => "not-allowed",
        };
        let _ = self.canvas.style().set_property("cursor", css);
    }

    fn write_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardWrite,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        clipboard::write(request, self.event_queue.clone())
    }

    fn read_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardRead,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        clipboard::read(request, self.event_queue.clone())
    }

    fn persistence(&self) -> BackbufferPersistence {
        BackbufferPersistence::Persistent
    }

    fn needs_redraw(&self) -> bool {
        self.display_info();
        self.backbuffer.needs_redraw()
    }

    fn end_flush(&mut self) -> Result<(), crate::render::RenderError> {
        self.backbuffer.acknowledge();
        Ok(())
    }

    fn physical_size(&self) -> (u32, u32) {
        (self.canvas.width(), self.canvas.height())
    }
}

// Layout dimensions stay in canvas units when a host scales the preview with CSS.
// getBoundingClientRect() includes that transform, clientWidth/Height do not.
fn canvas_layout_size(canvas: &HtmlCanvasElement) -> (u16, u16) {
    (
        crate::surface::saturating_u16(canvas.client_width().max(1)),
        crate::surface::saturating_u16(canvas.client_height().max(1)),
    )
}

fn apply_canvas_presentation_css(canvas: &HtmlCanvasElement, options: PresentationOptions) {
    let style = canvas.style();
    match options.present_filter {
        PresentFilter::Nearest => {
            let _ = style.set_property("image-rendering", "pixelated");
        }
        PresentFilter::Linear => {
            let _ = style.remove_property("image-rendering");
        }
    }
    match options.scale_policy {
        ScalePolicy::Virtual { fit, .. } => {
            let value = match fit {
                VirtualFit::Contain => "contain",
                VirtualFit::Cover => "cover",
                VirtualFit::Stretch => "fill",
            };
            let _ = style.set_property("object-fit", value);
        }
        ScalePolicy::Native | ScalePolicy::Integer { .. } | ScalePolicy::ByteBudget { .. } => {
            let _ = style.remove_property("object-fit");
        }
    }
}

/// `set_width` / `set_height` blank the backing store on every
/// assignment, so the `if !=` guards skip same-size frames.
/// Fractional DPR is preserved under [`ScalePolicy::Native`].
fn sync_canvas_size(
    canvas: &HtmlCanvasElement,
    logical_size: Option<(u16, u16)>,
    scale_override: Option<Fixed>,
    policy: ScalePolicy,
) -> (ResolvedPresentation, bool) {
    let window = web_sys::window().expect("no global `window`");
    let dpr = window.device_pixel_ratio().max(1.0);
    let device_scale = scale_override
        .filter(|value| *value > Fixed::ZERO)
        .unwrap_or_else(|| Fixed::from_f32(dpr as f32).max(Fixed::ONE));
    let (display_width, display_height) = canvas_layout_size(canvas);
    let resolved = if matches!(policy, ScalePolicy::Native) {
        let metrics = crate::surface::canvas_metrics(
            display_width,
            display_height,
            device_scale,
            logical_size,
        );
        ResolvedPresentation {
            logical_width: metrics.logical_width,
            logical_height: metrics.logical_height,
            physical_width: crate::surface::saturating_u16_from_u32(metrics.physical_width).max(1),
            physical_height: crate::surface::saturating_u16_from_u32(metrics.physical_height)
                .max(1),
            scale: metrics.scale,
            present_rect: [
                0,
                0,
                i32::try_from(metrics.physical_width.max(1)).unwrap_or(i32::MAX),
                i32::try_from(metrics.physical_height.max(1)).unwrap_or(i32::MAX),
            ],
            host_physical: [
                metrics.physical_width.max(1),
                metrics.physical_height.max(1),
            ],
        }
    } else {
        let host_scale = f64::from(device_scale.to_f32());
        let host_pw = (f64::from(display_width) * host_scale).round().max(1.0) as u32;
        let host_ph = (f64::from(display_height) * host_scale).round().max(1.0) as u32;
        resolve_presentation([host_pw, host_ph], device_scale, policy, 4)
    };
    let phys_w = u32::from(resolved.physical_width);
    let phys_h = u32::from(resolved.physical_height);
    let reset = canvas.width() != phys_w || canvas.height() != phys_h;
    if canvas.width() != phys_w {
        canvas.set_width(phys_w);
    }
    if canvas.height() != phys_h {
        canvas.set_height(phys_h);
    }
    (resolved, reset)
}

#[allow(clippy::too_many_arguments)]
fn attach_listeners(
    canvas: &HtmlCanvasElement,
    queue: &EventQueue,
    logical_size: &LogicalSize,
    presentation: &SharedPresentation,
    focus: &Rc<DomFocus>,
    in_flight_window_mode: &InFlightWindowMode,
    window_mode_outcome: &WindowModeOutcome,
    prevent_context_menu: bool,
    capture_navigation_keys: bool,
) -> Vec<Listener> {
    use super::web_input::{PointerPhase, WebPointers};
    let pointers = Rc::new(RefCell::new(WebPointers::new()));
    let mut listeners = Vec::with_capacity(20);
    if prevent_context_menu {
        for name in ["contextmenu", "auxclick"] {
            let closure = Closure::<dyn FnMut(JsValue)>::new(move |raw: JsValue| {
                let evt: web_sys::Event = raw.unchecked_into();
                evt.prevent_default();
            });
            listeners.push(register_listener(canvas.clone().into(), name, closure));
        }
    }
    clipboard::attach(
        &canvas.owner_document().expect("canvas document"),
        queue,
        focus,
        &mut listeners,
    );
    let viewport = (logical_size, presentation);
    listeners.push(pointer_listener(
        canvas,
        queue,
        viewport,
        &pointers,
        focus,
        "pointerdown",
        PointerPhase::Down,
    ));
    listeners.push(pointer_listener(
        canvas,
        queue,
        viewport,
        &pointers,
        focus,
        "pointermove",
        PointerPhase::Move,
    ));
    listeners.push(pointer_listener(
        canvas,
        queue,
        viewport,
        &pointers,
        focus,
        "pointerup",
        PointerPhase::Up,
    ));
    listeners.push(pointer_listener(
        canvas,
        queue,
        viewport,
        &pointers,
        focus,
        "pointercancel",
        PointerPhase::Cancel,
    ));
    listeners.push(pointer_listener(
        canvas,
        queue,
        viewport,
        &pointers,
        focus,
        "lostpointercapture",
        PointerPhase::Cancel,
    ));
    listeners.push(pointer_listener(
        canvas,
        queue,
        viewport,
        &pointers,
        focus,
        "pointerenter",
        PointerPhase::Enter,
    ));
    listeners.push(pointer_listener(
        canvas,
        queue,
        viewport,
        &pointers,
        focus,
        "pointerleave",
        PointerPhase::Leave,
    ));
    listeners.push(wheel_listener(canvas, queue, logical_size, presentation));
    listeners.push(keyboard_listener(
        canvas.clone().into(),
        queue,
        "keydown",
        true,
        None,
        KeyboardSource::Canvas,
        capture_navigation_keys,
    ));
    listeners.push(keyboard_listener(
        canvas.clone().into(),
        queue,
        "keyup",
        false,
        None,
        KeyboardSource::Canvas,
        capture_navigation_keys,
    ));
    let window = web_sys::window().expect("no global window");
    let document = canvas.owner_document().expect("canvas document");
    let targets: [(EventTarget, [&str; 2]); 2] = [
        (document.clone().into(), ["focusin", "focusout"]),
        (window.clone().into(), ["focus", "blur"]),
    ];
    for (target, names) in targets {
        for name in names {
            let focus = focus.clone();
            let document = document.clone();
            let queue = queue.clone();
            let pointers = pointers.clone();
            let closure = Closure::<dyn FnMut(JsValue)>::new(move |raw: JsValue| {
                if focus.transferring.get() {
                    return;
                }
                let related = raw
                    .dyn_ref::<web_sys::FocusEvent>()
                    .and_then(web_sys::FocusEvent::related_target)
                    .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
                let focused = if name == "blur" {
                    false
                } else if name == "focusout" {
                    related
                        .as_ref()
                        .is_some_and(|target| focus.contains(target))
                } else {
                    focus.focused(&document)
                };
                enqueue_host_focus(focused, &queue, &pointers);
            });
            listeners.push(register_listener(target.clone(), name, closure));
        }
    }
    let observed_document = document.clone();
    let visibility_queue = queue.clone();
    let visibility_pointers = pointers.clone();
    listeners.push(register_listener(
        document.clone().into(),
        "visibilitychange",
        Closure::<dyn FnMut(JsValue)>::new(move |_| {
            if observed_document.hidden() {
                visibility_pointers.borrow_mut().clear();
            }
            visibility_queue
                .borrow_mut()
                .push_back(InputEvent::HostVisibility {
                    visible: !observed_document.hidden(),
                });
        }),
    ));
    let fs_in_flight = in_flight_window_mode.clone();
    let fs_outcome = window_mode_outcome.clone();
    listeners.push(register_listener(
        document.clone().into(),
        "fullscreenerror",
        Closure::<dyn FnMut(JsValue)>::new(move |_| {
            if let Some(request) = fs_in_flight.take() {
                fs_outcome.set(Some((request, Err(super::WindowModeError::Backend))));
            }
        }),
    ));
    let pagehide_queue = queue.clone();
    let pagehide_pointers = pointers.clone();
    if let Ok(Some(mql)) = window.match_media("(prefers-color-scheme: dark)") {
        let scheme_queue = queue.clone();
        let observed_mql = mql.clone();
        listeners.push(register_listener(
            mql.into(),
            "change",
            Closure::<dyn FnMut(JsValue)>::new(move |_| {
                let scheme = if observed_mql.matches() {
                    crate::ui::ColorScheme::Dark
                } else {
                    crate::ui::ColorScheme::Light
                };
                scheme_queue
                    .borrow_mut()
                    .push_back(InputEvent::ColorSchemeChanged(scheme));
            }),
        ));
    }
    listeners.push(register_listener(
        window.into(),
        "pagehide",
        Closure::<dyn FnMut(JsValue)>::new(move |_| {
            pagehide_pointers.borrow_mut().clear();
            pagehide_queue
                .borrow_mut()
                .push_back(InputEvent::HostVisibility { visible: false });
        }),
    ));
    enqueue_host_focus(focus.focused(&document), queue, &pointers);
    attach_file_drop_listeners(canvas, queue, logical_size, presentation, &mut listeners);
    queue.borrow_mut().push_back(InputEvent::HostVisibility {
        visible: !document.hidden(),
    });
    listeners
}

fn attach_file_drop_listeners(
    canvas: &HtmlCanvasElement,
    queue: &EventQueue,
    logical_size: &LogicalSize,
    presentation: &SharedPresentation,
    listeners: &mut Vec<Listener>,
) {
    // dragover
    {
        let q = queue.clone();
        let canvas_for_rect = canvas.clone();
        let logical_size = logical_size.clone();
        let presentation = presentation.clone();
        let closure = Closure::<dyn FnMut(JsValue)>::new(move |raw: JsValue| {
            let evt: DragEvent = raw.unchecked_into();
            evt.prevent_default();
            let rect = canvas_for_rect.get_bounding_client_rect();
            let state = presentation.get();
            let (x, y) = map_event_coordinates(
                &rect,
                evt.client_x() as f64,
                evt.client_y() as f64,
                &canvas_for_rect,
                logical_size.get(),
                state,
            );
            let raw_count = evt.data_transfer().map_or(1, |dt| {
                let items = dt.items().length();
                let files = dt.files().map_or(0, |f| f.length());
                items.max(files).max(1)
            });
            let count = crate::surface::saturating_u16_from_u32(raw_count).max(1);
            q.borrow_mut()
                .push_back(InputEvent::FileHovered { count, x, y });
        });
        listeners.push(register_listener(
            canvas.clone().into(),
            "dragover",
            closure,
        ));
    }
    // dragleave
    {
        let q = queue.clone();
        let closure = Closure::<dyn FnMut(JsValue)>::new(move |raw: JsValue| {
            let evt: DragEvent = raw.unchecked_into();
            evt.prevent_default();
            q.borrow_mut().push_back(InputEvent::FileHoverCancelled);
        });
        listeners.push(register_listener(
            canvas.clone().into(),
            "dragleave",
            closure,
        ));
    }
    // drop
    {
        let q = queue.clone();
        let closure = Closure::<dyn FnMut(JsValue)>::new(move |raw: JsValue| {
            let evt: DragEvent = raw.unchecked_into();
            evt.prevent_default();
            let Some(files) = evt.data_transfer().and_then(|dt| dt.files()) else {
                q.borrow_mut().push_back(InputEvent::FileHoverCancelled);
                return;
            };
            let len = files.length();
            if len == 0 {
                q.borrow_mut().push_back(InputEvent::FileHoverCancelled);
                return;
            }
            for i in 0..len {
                let Some(file) = files.get(i) else {
                    continue;
                };
                let name = file.name();
                let promise = file.array_buffer();
                let q_file = q.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    if let Ok(buf) = wasm_bindgen_futures::JsFuture::from(promise).await {
                        let bytes: alloc::sync::Arc<[u8]> =
                            js_sys::Uint8Array::new(&buf).to_vec().into();
                        q_file.borrow_mut().push_back(InputEvent::FileDropped(
                            ExternalFile::from_bytes(name, bytes),
                        ));
                    }
                });
            }
        });
        listeners.push(register_listener(canvas.clone().into(), "drop", closure));
    }
}

fn enqueue_host_focus(
    focused: bool,
    queue: &EventQueue,
    pointers: &Rc<RefCell<super::web_input::WebPointers>>,
) {
    if !focused {
        pointers.borrow_mut().clear();
    }
    queue
        .borrow_mut()
        .push_back(InputEvent::HostFocus { focused });
}

fn pointer_listener(
    canvas: &HtmlCanvasElement,
    queue: &EventQueue,
    (logical_size, presentation): (&LogicalSize, &SharedPresentation),
    pointers: &Rc<RefCell<super::web_input::WebPointers>>,
    focus: &Rc<DomFocus>,
    name: &str,
    phase: super::web_input::PointerPhase,
) -> Listener {
    let q = queue.clone();
    let pointers = pointers.clone();
    let types = PointerTypes::new();
    // Capture so move/up keep firing once the cursor leaves the canvas.
    let capture_on_down = name == "pointerdown";
    let canvas_for_capture = canvas.clone();
    let canvas_for_rect = canvas.clone();
    let logical_size = logical_size.clone();
    let presentation = presentation.clone();
    let focus = focus.clone();
    let closure = Closure::<dyn FnMut(JsValue)>::new(move |raw: JsValue| {
        let evt: PointerEvent = raw.unchecked_into();
        let kind = types.classify(&evt);
        use super::web_input::PointerPhase;
        let button = match phase {
            PointerPhase::Down | PointerPhase::Up => {
                let Some(button) = super::web_input::pointer_button(kind, evt.button()) else {
                    return;
                };
                Some(button)
            }
            _ => None,
        };
        evt.prevent_default();
        if capture_on_down {
            let document = canvas_for_capture
                .owner_document()
                .expect("canvas document");
            if !focus.focused(&document) {
                let _ = canvas_for_capture.focus();
            }
            let _ = canvas_for_capture.set_pointer_capture(evt.pointer_id());
        }
        let Some(id) = pointers
            .borrow_mut()
            .translate(evt.pointer_id(), kind, phase)
        else {
            return;
        };
        // `offset_x/y` is relative to the canvas backing-store box, which
        // diverges from the CSS box once the canvas is resized (or pointer
        // capture is held); `client_x/y - rect` is the reliable CSS-space
        // coordinate.
        let rect = canvas_for_rect.get_bounding_client_rect();
        let state = presentation.get();
        let (x, y) = map_event_coordinates(
            &rect,
            evt.client_x() as f64,
            evt.client_y() as f64,
            &canvas_for_rect,
            logical_size.get(),
            state,
        );
        let mut queue = q.borrow_mut();
        queue.push_back(match phase {
            PointerPhase::Down => InputEvent::PointerDown {
                kind,
                id,
                button: button.expect("down button"),
                x,
                y,
            },
            PointerPhase::Move => InputEvent::PointerMove { kind, id, x, y },
            PointerPhase::Up => InputEvent::PointerUp {
                kind,
                id,
                button: button.expect("up button"),
                x,
                y,
            },
            PointerPhase::Cancel => InputEvent::PointerCancel { kind, id, x, y },
            PointerPhase::Enter => InputEvent::PointerEnter { kind, id },
            PointerPhase::Leave => InputEvent::PointerLeave { kind, id },
        });
        if matches!(phase, super::web_input::PointerPhase::Enter) {
            queue.push_back(InputEvent::PointerMove { kind, id, x, y });
        }
    });
    register_listener(canvas.clone().into(), name, closure)
}

struct PointerTypes {
    property: JsValue,
    mouse: JsValue,
    touch: JsValue,
    pen: JsValue,
}

impl PointerTypes {
    fn new() -> Self {
        Self {
            property: JsValue::from_str("pointerType"),
            mouse: JsValue::from_str("mouse"),
            touch: JsValue::from_str("touch"),
            pen: JsValue::from_str("pen"),
        }
    }

    fn classify(&self, event: &PointerEvent) -> PointerKind {
        // Keep platform strings in JS rather than allocating a Rust String per event.
        let value =
            js_sys::Reflect::get(event.as_ref(), &self.property).unwrap_or(JsValue::UNDEFINED);
        if value == self.mouse {
            PointerKind::Mouse
        } else if value == self.touch {
            PointerKind::Touch
        } else if value == self.pen {
            PointerKind::Pen
        } else {
            PointerKind::Unknown
        }
    }
}

fn register_listener(
    target: EventTarget,
    name: &str,
    closure: Closure<dyn FnMut(JsValue)>,
) -> Listener {
    target
        .add_event_listener_with_callback(name, closure.as_ref().unchecked_ref())
        .expect("addEventListener");
    Listener {
        target,
        event: name.into(),
        closure,
    }
}

fn wheel_listener(
    canvas: &HtmlCanvasElement,
    queue: &EventQueue,
    logical_size: &LogicalSize,
    presentation: &SharedPresentation,
) -> Listener {
    let q = queue.clone();
    let canvas_for_rect = canvas.clone();
    let logical_size = logical_size.clone();
    let presentation = presentation.clone();
    let closure = Closure::<dyn FnMut(JsValue)>::new(move |raw: JsValue| {
        let evt: WheelEvent = raw.unchecked_into();
        evt.prevent_default();
        let rect = canvas_for_rect.get_bounding_client_rect();
        let state = presentation.get();
        let (x, y) = map_event_coordinates(
            &rect,
            evt.client_x() as f64,
            evt.client_y() as f64,
            &canvas_for_rect,
            logical_size.get(),
            state,
        );
        let mode = evt.delta_mode();
        let Some((dx, dy)) = (if matches!(state.options.scale_policy, ScalePolicy::Native) {
            let size = logical_size
                .get()
                .unwrap_or_else(|| canvas_layout_size(&canvas_for_rect));
            super::web_input::wheel_delta(
                evt.delta_x(),
                evt.delta_y(),
                mode,
                (rect.width(), rect.height()),
                Some(size),
            )
        } else {
            super::web_input::wheel_delta_presented(
                evt.delta_x(),
                evt.delta_y(),
                mode,
                (rect.width(), rect.height()),
                state.resolved,
            )
        }) else {
            return;
        };
        if evt.ctrl_key() || evt.meta_key() {
            q.borrow_mut().push_back(InputEvent::Magnify {
                delta: Fixed::from_f32(dy.to_f32() * 0.005),
                x,
                y,
            });
        } else {
            q.borrow_mut().push_back(InputEvent::Wheel { dx, dy, x, y });
        }
    });
    register_listener(canvas.clone().into(), "wheel", closure)
}

fn invoke_fullscreen_method(
    target: &JsValue,
    method: &str,
) -> Result<Option<js_sys::Promise>, super::WindowModeError> {
    let function = js_sys::Reflect::get(target, &JsValue::from_str(method))
        .map_err(|_| super::WindowModeError::Backend)?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| super::WindowModeError::Unavailable)?;
    let result = function
        .call0(target)
        .map_err(|_| super::WindowModeError::Backend)?;
    if result.is_undefined() || result.is_null() {
        Ok(None)
    } else {
        Ok(result.dyn_into::<js_sys::Promise>().ok())
    }
}

fn map_event_coordinates(
    rect: &web_sys::DomRect,
    client_x: f64,
    client_y: f64,
    canvas: &HtmlCanvasElement,
    logical_size: Option<(u16, u16)>,
    state: PresentationState,
) -> (Fixed, Fixed) {
    let rel_x = Fixed::from_f32((client_x - rect.left()) as f32);
    let rel_y = Fixed::from_f32((client_y - rect.top()) as f32);
    let rect_w = Fixed::from_f32(rect.width() as f32);
    let rect_h = Fixed::from_f32(rect.height() as f32);
    if matches!(state.options.scale_policy, ScalePolicy::Native) {
        let (logical_width, logical_height) =
            logical_size.unwrap_or_else(|| canvas_layout_size(canvas));
        (
            crate::surface::canvas_axis_coordinate(rel_x, rect_w, logical_width),
            crate::surface::canvas_axis_coordinate(rel_y, rect_h, logical_height),
        )
    } else {
        state
            .resolved
            .map_host_point(rel_x, rel_y, (rect_w, rect_h))
    }
}

fn keyboard_listener(
    target: EventTarget,
    queue: &EventQueue,
    name: &str,
    pressed: bool,
    composing: Option<Rc<Cell<bool>>>,
    source: KeyboardSource,
    capture_navigation_keys: bool,
) -> Listener {
    let q = queue.clone();
    let closure = Closure::<dyn FnMut(JsValue)>::new(move |raw: JsValue| {
        let evt: KeyboardEvent = raw.unchecked_into();
        let input = super::web_input::keyboard_input(
            source,
            evt.key(),
            pressed,
            crate::input::event::input::KeyModifiers {
                shift: evt.shift_key(),
                control: evt.ctrl_key(),
                alt: evt.alt_key(),
                meta: evt.meta_key(),
            },
            evt.repeat(),
            evt.is_composing()
                || evt.key_code() == 229
                || composing.as_ref().is_some_and(|state| state.get()),
            super::keyboard::from_web(&evt.code()),
            capture_navigation_keys,
        );
        if input.prevent_default {
            evt.prevent_default();
        }
        let mut queue = q.borrow_mut();
        if let Some(key) = input.key {
            queue.push_back(key.into());
        }
        if let Some(text) = input.text {
            queue.push_back(text.into());
        }
    });
    register_listener(target, name, closure)
}
