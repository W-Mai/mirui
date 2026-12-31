use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::mem::ManuallyDrop;
use std::time::Instant;

use sdl2::EventPump;
use sdl2::event::Event;
use sdl2::pixels::PixelFormatEnum;
use sdl2::rect::Rect as SdlRect;
use sdl2::render::{Canvas, Texture as SdlTexture, TextureCreator};
use sdl2::video::{Window, WindowContext};

use super::{
    CursorIcon, DisplayInfo, FramebufferAccess, InputEvent, PresentFilter, PresentationOptions,
    PresentationSurfaceBuilder, ResolvedPresentation, SafeAreaInsets, ScalePolicy, Surface,
    VsyncSurfaceBuilder, WakeLockSurfaceBuilder, WindowChromeInsets, WindowControl, WindowMode,
    WindowOptions, WindowSurfaceBuilder, resolve_presentation,
};
use crate::render::texture::{ColorFormat, Texture};
use crate::types::Fixed;

/// Failure to initialize an [`SdlSurface`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SdlSurfaceError {
    InvalidSize,
    Backend(String),
}

impl core::fmt::Display for SdlSurfaceError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidSize => f.write_str("SDL window dimensions must be nonzero"),
            Self::Backend(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for SdlSurfaceError {}

/// Chainable builder for [`SdlSurface`].
#[derive(Clone, Debug)]
#[must_use]
pub struct SdlSurfaceBuilder {
    window: WindowOptions,
    presentation: PresentationOptions,
    vsync: bool,
    keep_screen_on: bool,
}

impl Default for SdlSurfaceBuilder {
    fn default() -> Self {
        Self {
            window: WindowOptions::default(),
            presentation: PresentationOptions::default(),
            vsync: true,
            keep_screen_on: false,
        }
    }
}

impl WindowSurfaceBuilder for SdlSurfaceBuilder {
    fn window_options_mut(&mut self) -> &mut WindowOptions {
        &mut self.window
    }
}

impl WakeLockSurfaceBuilder for SdlSurfaceBuilder {
    fn keep_screen_on(mut self, enabled: bool) -> Self {
        self.keep_screen_on = enabled;
        self
    }
}

impl PresentationSurfaceBuilder for SdlSurfaceBuilder {
    fn presentation_options_mut(&mut self) -> &mut PresentationOptions {
        &mut self.presentation
    }
}

impl VsyncSurfaceBuilder for SdlSurfaceBuilder {
    fn vsync(mut self, enabled: bool) -> Self {
        self.vsync = enabled;
        self
    }
}

impl SdlSurfaceBuilder {
    /// Open the SDL window and allocate its backing framebuffer and streaming texture.
    pub fn build(self) -> Result<SdlSurface, SdlSurfaceError> {
        if self.window.width == 0 || self.window.height == 0 {
            return Err(SdlSurfaceError::InvalidSize);
        }
        let sdl = super::sdl_events::init()
            .map_err(|e| SdlSurfaceError::Backend(alloc::format!("SDL2 init failed: {e}")))?;
        let video = sdl
            .video()
            .map_err(|e| SdlSurfaceError::Backend(alloc::format!("SDL2 video init failed: {e}")))?;
        if self.keep_screen_on {
            video.disable_screen_saver();
        }
        let mut window_builder = video.window(
            &self.window.title,
            u32::from(self.window.width),
            u32::from(self.window.height),
        );
        window_builder.position_centered().allow_highdpi();
        match self.window.mode {
            WindowMode::Windowed if self.window.resizable => {
                window_builder.resizable();
            }
            WindowMode::Windowed => {}
            WindowMode::FullscreenDesktop => {
                window_builder.fullscreen_desktop();
            }
        }
        super::sdl_events::apply_sdl_builder_chrome(&mut window_builder, self.window.chrome);
        let mut window = window_builder.build().map_err(|e| {
            SdlSurfaceError::Backend(alloc::format!("SDL2 window creation failed: {e}"))
        })?;
        super::sdl_events::apply_sdl_post_create_chrome(&window, self.window.chrome);
        if let Some((min_w, min_h)) = self.window.min_size {
            window
                .set_minimum_size(u32::from(min_w), u32::from(min_h))
                .map_err(|e| {
                    SdlSurfaceError::Backend(alloc::format!("SDL2 minimum size failed: {e}"))
                })?;
        }
        if let Some((max_w, max_h)) = self.window.max_size {
            window
                .set_maximum_size(u32::from(max_w), u32::from(max_h))
                .map_err(|e| {
                    SdlSurfaceError::Backend(alloc::format!("SDL2 maximum size failed: {e}"))
                })?;
        }
        let mut canvas_builder = window.into_canvas();
        if self.vsync {
            canvas_builder = canvas_builder.present_vsync();
        }
        let canvas = canvas_builder
            .build()
            .map_err(|e| SdlSurfaceError::Backend(alloc::format!("SDL2 canvas failed: {e}")))?;
        let event_pump = sdl
            .event_pump()
            .map_err(|e| SdlSurfaceError::Backend(alloc::format!("SDL2 event pump failed: {e}")))?;
        let text_input = super::sdl_events::NativeTextInput::new(
            &video,
            sdl.event().map_err(|e| {
                SdlSurfaceError::Backend(alloc::format!("SDL2 event subsystem failed: {e}"))
            })?,
        );
        #[cfg(target_os = "macos")]
        let menu = super::native_menu::SdlMenu::new(
            canvas.window(),
            sdl.event().map_err(|e| {
                SdlSurfaceError::Backend(alloc::format!("SDL2 event subsystem failed: {e}"))
            })?,
        )
        .map_err(|e| {
            SdlSurfaceError::Backend(alloc::format!("SDL2 native menu registration failed: {e}"))
        })?;

        let (win_w, _) = canvas.window().size();
        let (draw_w, draw_h) = canvas.output_size().map_err(|e| {
            SdlSurfaceError::Backend(alloc::format!("SDL2 output size failed: {e}"))
        })?;
        if draw_w == 0 || draw_h == 0 {
            return Err(SdlSurfaceError::InvalidSize);
        }
        let device_scale = Fixed::from_ratio(
            i32::try_from(draw_w).unwrap_or(i32::MAX),
            i32::try_from(win_w.max(1)).unwrap_or(1),
        );
        let resolved = resolve_presentation(
            [draw_w, draw_h],
            device_scale,
            self.presentation.scale_policy,
            4,
        );
        let phys_w = resolved.physical_width;
        let phys_h = resolved.physical_height;

        let byte_len = usize::from(phys_w)
            .checked_mul(usize::from(phys_h))
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or(SdlSurfaceError::InvalidSize)?;
        let buf = vec![0u8; byte_len];

        let texture_creator = Box::into_raw(Box::new(canvas.texture_creator()));
        // SAFETY: `texture_creator` stays pinned at this heap address for the
        // lifetime of `SdlSurface` and is reclaimed in `Drop` only after `tex`
        // is dropped (or immediately below if texture creation fails).
        let mut tex = match unsafe { &*texture_creator }.create_texture_streaming(
            PixelFormatEnum::RGBA32,
            u32::from(phys_w),
            u32::from(phys_h),
        ) {
            Ok(tex) => ManuallyDrop::new(tex),
            Err(err) => {
                unsafe { drop(Box::from_raw(texture_creator)) };
                return Err(SdlSurfaceError::Backend(alloc::format!(
                    "SDL2 texture creation failed: {err}"
                )));
            }
        };
        apply_texture_scale_mode(&mut tex, self.presentation.present_filter);

        #[cfg(target_os = "linux")]
        let clipboard = {
            let mut clipboard = super::host_clipboard::linux::Clipboard::default();
            // The clipboard field is dropped before the canvas and its native window.
            unsafe {
                clipboard.attach_sdl(canvas.window());
            }
            clipboard
        };

        let mut controller = super::sdl_events::SdlWindowController::new(self.window.chrome);
        controller.refresh_chrome_metrics(canvas.window());

        Ok(SdlSurface {
            size_host: None,
            window_mode_host: None,
            controller,
            #[cfg(target_os = "macos")]
            menu,
            tex,
            texture_creator,
            texture_lost: false,
            canvas,
            pending_present: false,
            needs_redraw: true,
            _event_pump: event_pump,
            text_input,
            #[cfg(target_os = "linux")]
            clipboard,
            #[cfg(target_os = "android")]
            clipboard: Default::default(),
            buf,
            width: phys_w,
            height: phys_h,
            scale: resolved.scale,
            presentation: self.presentation,
            resolved,
            last_mouse_x: Fixed::ZERO,
            last_mouse_y: Fixed::ZERO,
            multi: MultiGestureState::default(),
            file_drop: super::sdl_events::SdlFileDropState::default(),
            pending: VecDeque::new(),
        })
    }
}

/// macOS trackpad pinch / rotate is delivered by SDL as `MultiGesture`,
/// which has no "end" sentinel; if no `MultiGesture` arrives within
/// this window we synthesize PointerUp for the two virtual fingers.
/// 50ms ≈ 3 frames at 60Hz — long enough to bridge a frame skip,
/// short enough that the gesture clearly ends when the user lifts.
const MULTI_GESTURE_TIMEOUT_MS: u128 = 50;

/// Half-distance between the two virtual fingers when the gesture
/// starts. The recognizer only sees relative scale, so the absolute
/// value doesn't matter for correctness — but a too-small initial
/// puts both virtual fingers on the same pixel and the
/// `initial_dist` clamp kicks in. 5% of min(w, h) is comfortably
/// above any reasonable subpixel rounding.
const INITIAL_DIST_FRAC: f32 = 0.05;

const VIRT_FINGER_A: u8 = 1;
const VIRT_FINGER_B: u8 = 2;

#[derive(Default)]
struct MultiGestureState {
    active: bool,
    f_a: (f32, f32),
    f_b: (f32, f32),
    last_event: Option<Instant>,
}

pub struct SdlSurface {
    size_host: Option<super::SurfaceSizeHost>,
    window_mode_host: Option<super::WindowModeHost>,
    controller: super::sdl_events::SdlWindowController,
    #[cfg(target_os = "android")]
    clipboard: super::host_clipboard::android::Clipboard,
    #[cfg(target_os = "macos")]
    menu: Option<super::native_menu::SdlMenu>,
    #[cfg(target_os = "linux")]
    clipboard: super::host_clipboard::linux::Clipboard,
    /// Streaming texture sized to the framebuffer; `flush` updates
    /// per-rect, `end_flush` does the single copy + present.
    ///
    /// `Drop` destroys `tex` before freeing `texture_creator`, and both sit
    /// before `canvas` so SDL destroys textures before the renderer that owns
    /// them, without leaking `TextureCreator`.
    tex: ManuallyDrop<SdlTexture<'static>>,
    texture_creator: *mut TextureCreator<WindowContext>,
    texture_lost: bool,
    canvas: Canvas<Window>,
    pending_present: bool,
    needs_redraw: bool,
    _event_pump: EventPump,
    text_input: super::sdl_events::NativeTextInput,
    buf: Vec<u8>,
    width: u16,
    height: u16,
    scale: Fixed,
    presentation: PresentationOptions,
    resolved: ResolvedPresentation,
    /// SDL `MouseWheel` doesn't carry cursor coordinates — cache them
    /// in resolved logical coordinates from `MouseMotion` so the forwarded
    /// `Wheel` has an accurate anchor.
    last_mouse_x: Fixed,
    last_mouse_y: Fixed,
    multi: MultiGestureState,
    file_drop: super::sdl_events::SdlFileDropState,
    /// Each SDL event can expand into multiple mirui events
    /// (MultiGesture → 2 PointerDowns / 2 PointerMoves; timeout → 2
    /// PointerUps). Surface returns one per `poll_event` call, so
    /// queue the rest.
    pending: VecDeque<InputEvent>,
}

impl Drop for SdlSurface {
    fn drop(&mut self) {
        // SAFETY: `tex` borrows `texture_creator` and must be destroyed first;
        // `texture_creator` came from `Box::into_raw` in `SdlSurfaceBuilder::build`
        // and is freed before `canvas` drops in field order.
        unsafe {
            ManuallyDrop::drop(&mut self.tex);
            drop(Box::from_raw(self.texture_creator));
        }
    }
}

impl SdlSurface {
    /// Open a windowed SDL2 surface with vsync enabled.
    pub fn new(title: &str, width: u16, height: u16) -> Result<Self, SdlSurfaceError> {
        Self::builder().title(title).size(width, height).build()
    }

    /// Create a chainable builder for window and vsync options.
    pub fn builder() -> SdlSurfaceBuilder {
        SdlSurfaceBuilder::default()
    }

    pub fn scale_factor(&self) -> Fixed {
        self.scale
    }

    /// Update the presentation scaling policy at runtime, reallocating the
    /// backing framebuffer and streaming texture if dimensions change.
    pub fn set_scale_policy(&mut self, policy: ScalePolicy) -> Result<(), super::SurfaceSizeError> {
        if self.presentation.scale_policy == policy {
            return Ok(());
        }
        self.presentation.scale_policy = policy;
        self.refresh_size()
    }

    /// Update the resampling filter used when presenting the streaming texture.
    pub fn set_present_filter(&mut self, filter: PresentFilter) {
        if self.presentation.present_filter == filter {
            return;
        }
        self.presentation.present_filter = filter;
        apply_texture_scale_mode(&mut self.tex, filter);
        self.pending_present = true;
    }

    fn map_window_point(&self, x: i32, y: i32) -> (Fixed, Fixed) {
        let (win_w, win_h) = self.canvas.window().size();
        self.resolved.map_host_point(
            Fixed::from_int(x),
            Fixed::from_int(y),
            (
                Fixed::from_int(i32::try_from(win_w.max(1)).unwrap_or(i32::MAX)),
                Fixed::from_int(i32::try_from(win_h.max(1)).unwrap_or(i32::MAX)),
            ),
        )
    }

    fn refresh_size(&mut self) -> Result<(), super::SurfaceSizeError> {
        let (draw_w, draw_h) = self
            .canvas
            .output_size()
            .map_err(|_| super::SurfaceSizeError::Backend)?;
        if draw_w == 0 || draw_h == 0 {
            return Ok(());
        }
        let logical = self.canvas.window().size();
        if logical.0 == 0 || logical.1 == 0 {
            return Ok(());
        }
        let device_scale = Fixed::from_ratio(
            i32::try_from(draw_w).map_err(|_| super::SurfaceSizeError::Restricted)?,
            i32::try_from(logical.0).map_err(|_| super::SurfaceSizeError::Restricted)?,
        );
        let resolved = resolve_presentation(
            [draw_w, draw_h],
            device_scale,
            self.presentation.scale_policy,
            4,
        );
        let width = resolved.physical_width;
        let height = resolved.physical_height;
        if (self.width, self.height) != (width, height) {
            let len = usize::from(width) * usize::from(height) * 4;
            // SAFETY: `texture_creator` lives until `Drop`, after `tex` is dropped.
            let mut texture = unsafe { &*self.texture_creator }
                .create_texture_streaming(
                    PixelFormatEnum::RGBA32,
                    u32::from(width),
                    u32::from(height),
                )
                .map_err(|_| super::SurfaceSizeError::Backend)?;
            apply_texture_scale_mode(&mut texture, self.presentation.present_filter);
            if len > self.buf.len() {
                self.buf
                    .try_reserve_exact(len - self.buf.len())
                    .map_err(|_| super::SurfaceSizeError::Backend)?;
            }
            self.buf.resize(len, 0);
            *self.tex = texture;
            self.width = width;
            self.height = height;
            self.needs_redraw = true;
        } else if self.resolved != resolved {
            self.pending_present = true;
        }
        self.scale = resolved.scale;
        self.resolved = resolved;
        if let Some(host) = &self.size_host {
            host.observe_size(resolved.logical_width, resolved.logical_height);
        }
        if let Some(host) = &self.window_mode_host {
            host.observe_mode(self.current_window_mode());
        }
        Ok(())
    }

    fn service_size_request(&mut self) {
        if self.size_host.is_none() {
            return;
        }
        if self.canvas.window().is_minimized() {
            return;
        }
        let Some(request) = self
            .size_host
            .as_ref()
            .and_then(super::SurfaceSizeHost::take_request)
        else {
            return;
        };
        let result =
            super::sdl_size::request(self.canvas.window_mut(), request.size()).and_then(|_| {
                self.refresh_size()?;
                let info = self.display_info();
                Ok((info.width, info.height))
            });
        self.size_host.as_ref().unwrap().complete(request, result);
    }

    fn current_window_mode(&self) -> WindowMode {
        super::sdl_window_mode(self.canvas.window())
    }

    fn service_window_mode_request(&mut self) {
        let Some(request) = self
            .window_mode_host
            .as_ref()
            .and_then(super::WindowModeHost::take_request)
        else {
            if let Some(host) = &self.window_mode_host {
                host.observe_mode(self.current_window_mode());
            }
            return;
        };
        let (result, observed_on_err) =
            match super::apply_sdl_window_mode(self.canvas.window_mut(), request.mode()) {
                Ok(actual) => match self.refresh_size() {
                    Ok(()) => (Ok(actual), None),
                    Err(_) => (Err(super::WindowModeError::Backend), Some(actual)),
                },
                Err(error) => (Err(error), None),
            };
        self.controller.sync_state(self.canvas.window());
        if let Some(host) = &self.window_mode_host {
            host.complete(request, result);
            if let Some(actual) = observed_on_err {
                host.observe_mode(actual);
            }
        }
    }

    fn handle_multi_gesture(
        &mut self,
        cx: f32,
        cy: f32,
        d_theta: f32,
        d_dist: f32,
        win_w: f32,
        win_h: f32,
    ) {
        if !self.multi.active {
            // Place the virtual fingers symmetrically on the horizontal
            // axis through the gesture center. Absolute orientation is
            // arbitrary — the recognizer only sees relative motion.
            let half = INITIAL_DIST_FRAC * win_w.min(win_h) / 2.0;
            self.multi.f_a = (cx - half, cy);
            self.multi.f_b = (cx + half, cy);
            self.multi.active = true;
            self.multi.last_event = Some(Instant::now());

            let (ax, ay) = self.multi.f_a;
            let (bx, by) = self.multi.f_b;
            self.pending.push_back(InputEvent::PointerDown {
                kind: crate::input::event::input::PointerKind::Touch,
                id: VIRT_FINGER_A,
                button: crate::input::event::input::PointerButton::Primary,
                x: Fixed::from(ax as i32),
                y: Fixed::from(ay as i32),
            });
            self.pending.push_back(InputEvent::PointerDown {
                kind: crate::input::event::input::PointerKind::Touch,
                id: VIRT_FINGER_B,
                button: crate::input::event::input::PointerButton::Primary,
                x: Fixed::from(bx as i32),
                y: Fixed::from(by as i32),
            });
            return;
        }

        rotate_scale_around(&mut self.multi.f_a, cx, cy, d_theta, 1.0 + d_dist);
        rotate_scale_around(&mut self.multi.f_b, cx, cy, d_theta, 1.0 + d_dist);
        // The recenter step keeps the midpoint consistent with the SDL
        // event's (x, y), preventing slow drift when finger pairs walk
        // across the trackpad.
        let mid = (
            (self.multi.f_a.0 + self.multi.f_b.0) / 2.0,
            (self.multi.f_a.1 + self.multi.f_b.1) / 2.0,
        );
        let dx = cx - mid.0;
        let dy = cy - mid.1;
        self.multi.f_a.0 += dx;
        self.multi.f_a.1 += dy;
        self.multi.f_b.0 += dx;
        self.multi.f_b.1 += dy;

        self.multi.last_event = Some(Instant::now());

        let (ax, ay) = self.multi.f_a;
        let (bx, by) = self.multi.f_b;
        self.pending.push_back(InputEvent::PointerMove {
            kind: crate::input::event::input::PointerKind::Touch,
            id: VIRT_FINGER_A,
            x: Fixed::from(ax as i32),
            y: Fixed::from(ay as i32),
        });
        self.pending.push_back(InputEvent::PointerMove {
            kind: crate::input::event::input::PointerKind::Touch,
            id: VIRT_FINGER_B,
            x: Fixed::from(bx as i32),
            y: Fixed::from(by as i32),
        });
    }

    fn end_multi_gesture(&mut self) {
        if !self.multi.active {
            return;
        }
        let (ax, ay) = self.multi.f_a;
        let (bx, by) = self.multi.f_b;
        self.pending.push_back(InputEvent::PointerUp {
            kind: crate::input::event::input::PointerKind::Touch,
            id: VIRT_FINGER_A,
            button: crate::input::event::input::PointerButton::Primary,
            x: Fixed::from(ax as i32),
            y: Fixed::from(ay as i32),
        });
        self.pending.push_back(InputEvent::PointerUp {
            kind: crate::input::event::input::PointerKind::Touch,
            id: VIRT_FINGER_B,
            button: crate::input::event::input::PointerButton::Primary,
            x: Fixed::from(bx as i32),
            y: Fixed::from(by as i32),
        });
        self.multi.active = false;
        self.multi.last_event = None;
    }
}

fn rotate_scale_around(p: &mut (f32, f32), cx: f32, cy: f32, theta: f32, scale: f32) {
    let dx = p.0 - cx;
    let dy = p.1 - cy;
    let s = theta.sin();
    let c = theta.cos();
    let rx = (dx * c - dy * s) * scale;
    let ry = (dx * s + dy * c) * scale;
    p.0 = cx + rx;
    p.1 = cy + ry;
}

impl crate::render::factory::DefaultRenderer for SdlSurface {
    type Factory = crate::render::factory::SwRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        crate::render::factory::SwRendererFactory::platform_default()
    }
}

impl Surface for SdlSurface {
    fn size_control(&mut self) -> Option<super::SurfaceSizeControl> {
        if !super::sdl_size::supported(self.canvas.window()) {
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
        let mode = self.current_window_mode();
        Some(
            self.window_mode_host
                .get_or_insert_with(|| super::WindowModeHost::new(mode))
                .control(),
        )
    }

    fn window_control(&mut self) -> Option<WindowControl> {
        Some(self.controller.window_control(self.canvas.window()))
    }

    fn window_chrome_insets(&self) -> WindowChromeInsets {
        self.controller.chrome_insets()
    }

    fn screen_radius(&self) -> Fixed {
        self.controller.screen_radius()
    }

    fn color_scheme(&self) -> Option<crate::ui::ColorScheme> {
        self.controller.color_scheme()
    }

    fn set_window_theme(&mut self, scheme: Option<crate::ui::ColorScheme>) {
        self.controller
            .set_window_theme(self.canvas.window(), scheme);
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        SafeAreaInsets::ZERO
    }

    fn service_user_gesture(&mut self) {
        self.controller
            .service_window_control(self.canvas.window_mut());
    }

    fn set_cursor(&mut self, cursor: CursorIcon) {
        self.controller.set_cursor(cursor);
    }
    fn display_info(&self) -> DisplayInfo {
        DisplayInfo::new(
            self.resolved.logical_width,
            self.resolved.logical_height,
            self.resolved.scale,
            ColorFormat::RGBA8888,
        )
    }

    fn physical_size(&self) -> (u32, u32) {
        (self.width as u32, self.height as u32)
    }

    fn begin_flush(&mut self) -> Result<(), crate::render::RenderError> {
        if self.texture_lost {
            // SAFETY: `texture_creator` lives until `Drop`, after `tex` is dropped.
            let mut texture = unsafe { &*self.texture_creator }
                .create_texture_streaming(
                    PixelFormatEnum::RGBA32,
                    u32::from(self.width),
                    u32::from(self.height),
                )
                .map_err(|_| crate::render::RenderError::BackendFailure)?;
            apply_texture_scale_mode(&mut texture, self.presentation.present_filter);
            *self.tex = texture;
            self.texture_lost = false;
        }
        self.pending_present = false;
        Ok(())
    }

    fn needs_redraw(&self) -> bool {
        self.needs_redraw
    }

    fn flush(
        &mut self,
        area: crate::types::PhysicalRect,
    ) -> Result<(), crate::render::RenderError> {
        // SDL `Texture::update` requires the rect to be inside the
        // texture, so clip first.
        let fx0 = i32::from(area.x());
        let fy0 = i32::from(area.y());
        let fx1 = i32::from(area.right().min(self.width));
        let fy1 = i32::from(area.bottom().min(self.height));
        if fx1 <= fx0 || fy1 <= fy0 {
            return Ok(());
        }
        let stride = self.width as usize * 4;
        let row_off = fy0 as usize * stride + fx0 as usize * 4;
        let row_w = (fx1 - fx0) as usize * 4;
        // `update` walks `pitch` per row and reads `row_w` bytes
        // each; the slice ends at the band's last pixel, not its
        // last full stride row.
        let band_rows = (fy1 - fy0) as usize;
        let band_len = (band_rows - 1) * stride + row_w;
        let sdl_rect = SdlRect::new(fx0, fy0, (fx1 - fx0) as u32, (fy1 - fy0) as u32);
        self.tex
            .update(sdl_rect, &self.buf[row_off..row_off + band_len], stride)
            .map_err(|_| crate::render::RenderError::BackendFailure)?;
        self.pending_present = true;
        Ok(())
    }

    fn end_flush(&mut self) -> Result<(), crate::render::RenderError> {
        if !self.pending_present {
            return Ok(());
        }
        let dst = if self.resolved.covers_host() {
            None
        } else {
            self.canvas
                .set_draw_color(sdl2::pixels::Color::RGB(0, 0, 0));
            self.canvas.clear();
            let [rx, ry, rw, rh] = self.resolved.present_rect;
            Some(SdlRect::new(rx, ry, rw.max(1) as u32, rh.max(1) as u32))
        };
        self.canvas
            .copy(&self.tex, None, dst)
            .map_err(|_| crate::render::RenderError::BackendFailure)?;
        let submission = crate::core::perf::submission("sdl.present");
        self.canvas.present();
        submission.finish(crate::core::perf::SubmissionOutcome::Issued);
        self.pending_present = false;
        self.needs_redraw = false;
        Ok(())
    }

    fn frame_end(&mut self) -> Result<(), crate::render::RenderError> {
        self.controller
            .service_window_control(self.canvas.window_mut());
        self.service_window_mode_request();
        self.end_flush()
    }

    fn abort_flush(&mut self) {
        self.pending_present = false;
    }

    fn set_text_input(&mut self, state: Option<crate::ui::text_input::TextInputState>) {
        let (win_w, win_h) = self.canvas.window().size();
        let resolved = self.resolved;
        self.text_input.set_mapped(state, |rect| {
            let (x, y, w, h) = resolved.map_logical_rect_to_host(
                rect,
                (
                    Fixed::from_int(i32::try_from(win_w.max(1)).unwrap_or(i32::MAX)),
                    Fixed::from_int(i32::try_from(win_h.max(1)).unwrap_or(i32::MAX)),
                ),
            );
            SdlRect::new(x, y, w, h)
        });
    }

    fn write_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardWrite,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        #[cfg(target_os = "linux")]
        if super::host_clipboard::linux::is_native(self.canvas.window()) {
            return self.clipboard.write(self.canvas.window(), request);
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            super::host_clipboard::write(request)
        }
        #[cfg(target_os = "windows")]
        {
            super::host_clipboard::write(self.canvas.window(), request)
        }
        #[cfg(target_os = "android")]
        {
            self.clipboard.write_sdl(request)
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "windows",
            target_os = "android"
        )))]
        {
            super::sdl_events::write_clipboard(self.canvas.window().subsystem(), request)
        }
    }

    fn read_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardRead,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        #[cfg(target_os = "linux")]
        if super::host_clipboard::linux::is_native(self.canvas.window()) {
            return self.clipboard.read(self.canvas.window(), request);
        }
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
        {
            super::host_clipboard::read(request)
        }
        #[cfg(target_os = "android")]
        {
            self.clipboard.read_sdl(request)
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "windows",
            target_os = "android"
        )))]
        {
            super::sdl_events::read_clipboard(self.canvas.window().subsystem(), request)
        }
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.controller
            .service_window_control(self.canvas.window_mut());
        if self.controller.take_close_requested() {
            self.pending.push_back(InputEvent::Quit);
        }
        if let Some(scheme) = self.controller.poll_color_scheme_change() {
            self.pending
                .push_back(InputEvent::ColorSchemeChanged(scheme));
        }
        self.service_window_mode_request();
        self.service_size_request();
        if let Some(e) = self.pending.pop_front() {
            return Some(e);
        }
        #[cfg(any(target_os = "linux", target_os = "android"))]
        if let Some(response) = self.clipboard.poll() {
            return Some(InputEvent::Clipboard(response));
        }
        if self.multi.active {
            if let Some(t) = self.multi.last_event {
                if t.elapsed().as_millis() > MULTI_GESTURE_TIMEOUT_MS {
                    self.end_multi_gesture();
                    return self.pending.pop_front();
                }
            }
        }

        loop {
            let event = super::sdl_events::poll();
            #[cfg(target_os = "android")]
            if let Some(event) = &event {
                self.clipboard.observe_sdl_event(event);
            }
            #[cfg(any(target_os = "linux", target_os = "android"))]
            if let Some(response) = self.clipboard.poll() {
                self.pending.push_back(InputEvent::Clipboard(response));
            }
            let Some(event) = event else {
                break;
            };
            #[cfg(target_os = "macos")]
            if let Some(input) = self.menu.as_ref().and_then(|menu| menu.input(&event)) {
                self.pending.push_back(input);
                continue;
            }
            match event {
                Event::Quit { .. } => self.pending.push_back(InputEvent::Quit),
                Event::RenderDeviceReset { .. } => {
                    self.texture_lost = true;
                    self.needs_redraw = true;
                    self.pending_present = false;
                }
                event @ (Event::KeyDown { .. } | Event::KeyUp { .. }) => {
                    if let Some(input) = self.text_input.keyboard_input(&event) {
                        self.pending.push_back(input);
                    }
                }
                Event::MouseButtonDown {
                    mouse_btn, x, y, ..
                } => {
                    if let Some(button) = super::sdl_events::mouse_button(mouse_btn) {
                        let (x, y) = self.map_window_point(x, y);
                        self.last_mouse_x = x;
                        self.last_mouse_y = y;
                        self.pending.push_back(InputEvent::PointerDown {
                            kind: crate::input::event::input::PointerKind::Mouse,
                            id: 0,
                            button,
                            x,
                            y,
                        });
                    }
                }
                Event::MouseButtonUp {
                    mouse_btn, x, y, ..
                } => {
                    if let Some(button) = super::sdl_events::mouse_button(mouse_btn) {
                        let (x, y) = self.map_window_point(x, y);
                        self.last_mouse_x = x;
                        self.last_mouse_y = y;
                        self.pending.push_back(InputEvent::PointerUp {
                            kind: crate::input::event::input::PointerKind::Mouse,
                            id: 0,
                            button,
                            x,
                            y,
                        });
                    }
                }
                Event::MouseMotion { x, y, .. } => {
                    let (x, y) = self.map_window_point(x, y);
                    self.last_mouse_x = x;
                    self.last_mouse_y = y;
                    self.pending.push_back(InputEvent::PointerMove {
                        kind: crate::input::event::input::PointerKind::Mouse,
                        id: 0,
                        x,
                        y,
                    });
                }
                Event::MouseWheel {
                    precise_x,
                    precise_y,
                    ..
                } => {
                    self.pending.push_back(super::sdl_events::wheel_input(
                        precise_x,
                        precise_y,
                        self.last_mouse_x,
                        self.last_mouse_y,
                    ));
                }
                Event::MultiGesture {
                    d_theta,
                    d_dist,
                    x,
                    y,
                    ..
                } => {
                    let (win_w, win_h) = self.canvas.window().size();
                    let (cx, cy) = self.resolved.map_host_point(
                        Fixed::from_f32(x * win_w.max(1) as f32),
                        Fixed::from_f32(y * win_h.max(1) as f32),
                        (
                            Fixed::from_int(i32::try_from(win_w.max(1)).unwrap_or(i32::MAX)),
                            Fixed::from_int(i32::try_from(win_h.max(1)).unwrap_or(i32::MAX)),
                        ),
                    );
                    let lw = f32::from(self.resolved.logical_width.max(1));
                    let lh = f32::from(self.resolved.logical_height.max(1));
                    self.handle_multi_gesture(cx.to_f32(), cy.to_f32(), d_theta, d_dist, lw, lh);
                }
                Event::TextInput { text, .. } => {
                    if let Some(input) = self.text_input.commit(text) {
                        self.pending.push_back(input);
                    }
                }
                Event::TextEditing {
                    text,
                    start,
                    length,
                    ..
                } => {
                    if let Some(input) = self.text_input.preedit(text, start, length) {
                        self.pending.push_back(input);
                    }
                }
                Event::Window { win_event, .. } => {
                    self.controller
                        .on_window_event(self.canvas.window(), win_event);
                    if matches!(
                        win_event,
                        sdl2::event::WindowEvent::SizeChanged(..)
                            | sdl2::event::WindowEvent::Resized(..)
                            | sdl2::event::WindowEvent::DisplayChanged(..)
                    ) {
                        if let Err(error) = self.refresh_size() {
                            crate::warn!("SDL size update failed: {:?}", error);
                        }
                    }
                    if matches!(
                        win_event,
                        sdl2::event::WindowEvent::Exposed
                            | sdl2::event::WindowEvent::Restored
                            | sdl2::event::WindowEvent::Shown
                    ) && !self.needs_redraw
                    {
                        self.pending_present = true;
                    }
                    if let Some(input) = super::sdl_events::pointer_window_input(win_event)
                        .or_else(|| super::sdl_events::host_window_input(win_event))
                    {
                        self.pending.push_back(input);
                    }
                }
                event @ (Event::DropBegin { .. }
                | Event::DropFile { .. }
                | Event::DropComplete { .. }) => {
                    if let Some(input) =
                        self.file_drop
                            .translate(&event, self.last_mouse_x, self.last_mouse_y)
                    {
                        self.pending.push_back(input);
                    }
                }
                _ => {}
            }
            if !self.text_input.has_pending_clear()
                && let Some(input) = self.pending.pop_front()
            {
                return Some(input);
            }
        }
        self.pending.pop_front().or_else(|| self.text_input.idle())
    }
}

impl FramebufferAccess for SdlSurface {
    fn framebuffer(&mut self) -> Texture<'_> {
        Texture::new(
            &mut self.buf,
            self.width,
            self.height,
            ColorFormat::RGBA8888,
        )
        .expect("valid pixel storage")
    }
}

fn apply_texture_scale_mode(tex: &mut SdlTexture<'_>, filter: PresentFilter) {
    let mode = match filter {
        PresentFilter::Nearest => sdl2::sys::SDL_ScaleMode::SDL_ScaleModeNearest,
        PresentFilter::Linear => sdl2::sys::SDL_ScaleMode::SDL_ScaleModeLinear,
    };
    // SAFETY: `tex.raw()` is a live SDL_Texture owned by `tex`.
    unsafe {
        sdl2::sys::SDL_SetTextureScaleMode(tex.raw(), mode);
    }
}
