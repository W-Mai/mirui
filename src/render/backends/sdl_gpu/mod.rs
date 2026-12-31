//! GPU-accelerated SDL backend.
//!
//! Where [`crate::surface::sdl::SdlSurface`] keeps a CPU byte buffer and uploads it each frame, `SdlGpuSurface` drives the SDL2 accelerated renderer directly: `canvas.fill_rect`, `canvas.copy`, and `SDL_RenderGeometry` for tessellated paths. Single-sample renderers with target-texture support retain GPU pixels between presents and receive one bounding damage update per frame. Multisampled windows retain their window MSAA and use full redraws when damaged. No CPU framebuffer or `FramebufferAccess` impl.

mod blit;
mod config;
mod device;
mod gradient;
mod label;
mod label_cache;
mod line;
mod path;
mod quad;
mod readback;
mod rect_fill;
mod rect_stroke;
mod target;
mod target_state;
mod tessellation;
mod texture_cache;

#[cfg(all(test, feature = "wgpu", not(target_arch = "wasm32")))]
pub(crate) use target::tests::source::{check_foreign_source, native_source, native_source_sized};

use alloc::rc::Rc;
use std::time::Instant;

use sdl2::EventPump;
use sdl2::event::Event;
use sdl2::render::Canvas as SdlCanvas;
use sdl2::video::Window;

pub use self::config::{SdlGpuDriver, SdlGpuError};
use self::device::Device;
use self::label_cache::LabelCache;
use self::tessellation::TessellationCache;
use self::texture_cache::TextureCache;
use crate::render::PlaneRequirements;
use crate::render::canvas::{Canvas, Paint};
use crate::render::command::{CompositeMode, DrawCommand};
use crate::render::factory::{
    ActiveFlush, DefaultRenderer, FramePaintContext, FullFrameFactory, PresentError,
    PresentTimings, ProjectiveFallbackSurface, RendererFactory, present_full_frame,
    snapshot_full_frame,
};
use crate::render::path::{Path, PathCmd};
use crate::render::projective_fallback::{ProjectiveFallback, ProjectiveFallbackPlan};
use crate::render::raster::{StrokeScratch, StrokeSpec};
use crate::render::renderer::{
    DrawRequest, FallbackRegion, ProjectiveDrawError, RenderError, RenderFeature, RenderRoute,
    Renderer,
};
use crate::render::texture::{ColorFormat, Texture};
use crate::types::{
    Color, Fixed, Fixed64, PhysicalRect, Point, Rect, Transform, Transform3D, Viewport,
};

use crate::core::cache::CacheInspect;
use crate::surface::{
    DisplayInfo, InputEvent, Msaa, MsaaSurfaceBuilder, Surface, VsyncSurfaceBuilder,
    WakeLockSurfaceBuilder, WindowMode, WindowOptions, WindowSurfaceBuilder,
};

fn paint_color(paint: &Paint) -> Color {
    match paint {
        Paint::Color(color) => *color,
        Paint::LinearGradient(gradient) => gradient
            .stops
            .first()
            .map(|stop| stop.color)
            .unwrap_or(Color::rgba(0, 0, 0, 0)),
        Paint::RadialGradient(gradient) => gradient
            .stops
            .first()
            .map(|stop| stop.color)
            .unwrap_or(Color::rgba(0, 0, 0, 0)),
    }
}

fn draw_geometry<T: sdl2::render::RenderTarget>(
    canvas: &mut SdlCanvas<T>,
    texture: Option<&sdl2::render::Texture<'_>>,
    vertices: &[sdl2_sys::SDL_Vertex],
    indices: Option<&[i32]>,
) -> Result<(), RenderError> {
    // SDL copies the vertices into its queue; all borrowed storage is live for this call.
    let result = unsafe {
        sdl2_sys::SDL_RenderGeometry(
            canvas.raw(),
            texture.map_or(core::ptr::null_mut(), |texture| texture.raw()),
            vertices.as_ptr(),
            vertices.len() as _,
            indices.map_or(core::ptr::null(), |indices| indices.as_ptr()),
            indices.map_or(0, |indices| indices.len()) as _,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(RenderError::BackendFailure)
    }
}

/// macOS trackpad pinch / rotate is delivered by SDL as `MultiGesture`,
/// which has no "end" sentinel; if no `MultiGesture` arrives within
/// this window we synthesize PointerUp for the two virtual fingers.
const MULTI_GESTURE_TIMEOUT_MS: u128 = 50;
/// Half-distance between the two virtual fingers when the gesture
/// starts. The recognizer only sees relative scale, so the absolute
/// value doesn't matter for correctness.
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

/// Builder for [`SdlGpuSurface`].
#[derive(Clone, Debug)]
#[must_use]
pub struct SdlGpuSurfaceBuilder {
    window: WindowOptions,
    driver: SdlGpuDriver,
    msaa: Option<Msaa>,
    vsync: bool,
    keep_screen_on: bool,
    geometry_cache_budget: Option<usize>,
    texture_cache_budget: Option<usize>,
}

impl Default for SdlGpuSurfaceBuilder {
    fn default() -> Self {
        Self {
            window: WindowOptions::default(),
            driver: SdlGpuDriver::OpenGl,
            msaa: None,
            vsync: true,
            keep_screen_on: false,
            geometry_cache_budget: None,
            texture_cache_budget: None,
        }
    }
}

impl WindowSurfaceBuilder for SdlGpuSurfaceBuilder {
    fn window_options_mut(&mut self) -> &mut WindowOptions {
        &mut self.window
    }
}

impl WakeLockSurfaceBuilder for SdlGpuSurfaceBuilder {
    fn keep_screen_on(mut self, enabled: bool) -> Self {
        self.keep_screen_on = enabled;
        self
    }
}

impl VsyncSurfaceBuilder for SdlGpuSurfaceBuilder {
    fn vsync(mut self, enabled: bool) -> Self {
        self.vsync = enabled;
        self
    }
}

impl MsaaSurfaceBuilder for SdlGpuSurfaceBuilder {
    fn msaa(mut self, msaa: Msaa) -> Self {
        self.msaa = Some(msaa);
        self
    }
}

impl SdlGpuSurfaceBuilder {
    /// Select the accelerated SDL render driver.
    pub fn driver(mut self, driver: SdlGpuDriver) -> Self {
        self.driver = driver;
        self
    }

    /// Forward a tessellated geometry cache budget to the surface's default renderer.
    pub fn geometry_cache_budget(mut self, bytes: usize) -> Self {
        self.geometry_cache_budget = Some(bytes);
        self
    }

    /// Forward an uploaded texture cache budget to the surface's default renderer.
    pub fn texture_cache_budget(mut self, bytes: usize) -> Self {
        self.texture_cache_budget = Some(bytes);
        self
    }

    /// Open the SDL window and initialize the accelerated renderer.
    pub fn build(self) -> Result<SdlGpuSurface, SdlGpuError> {
        use self::config::backend_error;
        if self.window.width == 0 || self.window.height == 0 {
            return Err(SdlGpuError::InvalidConfig(
                "window dimensions must be nonzero",
            ));
        }
        let msaa = self.msaa.unwrap_or(match self.driver {
            SdlGpuDriver::Auto => Msaa::Off,
            SdlGpuDriver::OpenGl | SdlGpuDriver::OpenGles2 => Msaa::Samples(4),
        });
        self.driver.validate(msaa)?;
        sdl2::hint::set("SDL_RENDER_SCALE_QUALITY", "0");
        let sdl = crate::surface::sdl_events::init().map_err(|e| backend_error("SDL init", e))?;
        let video = sdl.video().map_err(|e| backend_error("SDL video", e))?;
        if self.keep_screen_on {
            video.disable_screen_saver();
        }
        let driver = self.driver.select(self::config::driver_names())?;
        self.driver.configure_gl(msaa)?;
        let mut window = video.window(
            &self.window.title,
            u32::from(self.window.width),
            u32::from(self.window.height),
        );
        window.position_centered().allow_highdpi();
        if driver.is_some() {
            window.opengl();
        }
        match self.window.mode {
            WindowMode::Windowed if self.window.resizable => {
                window.resizable();
            }
            WindowMode::Windowed => {}
            WindowMode::FullscreenDesktop => {
                window.fullscreen_desktop();
            }
        }
        crate::surface::sdl_events::apply_sdl_builder_chrome(&mut window, self.window.chrome);
        let mut window = window.build().map_err(|e| backend_error("SDL window", e))?;
        crate::surface::sdl_events::apply_sdl_post_create_chrome(&window, self.window.chrome);
        if let Some((min_w, min_h)) = self.window.min_size {
            window
                .set_minimum_size(u32::from(min_w), u32::from(min_h))
                .map_err(|e| backend_error("SDL min size", e))?;
        }
        if let Some((max_w, max_h)) = self.window.max_size {
            window
                .set_maximum_size(u32::from(max_w), u32::from(max_h))
                .map_err(|e| backend_error("SDL max size", e))?;
        }
        let mut canvas_builder = window.into_canvas().accelerated();
        if let Some(index) = driver {
            canvas_builder = canvas_builder.index(index);
        }
        if self.vsync {
            canvas_builder = canvas_builder.present_vsync();
        }
        let canvas = canvas_builder
            .build()
            .map_err(|e| backend_error("SDL renderer", e))?;
        self.driver.verify_gl(msaa)?;
        let viewport = self::config::viewport(
            canvas.window().size(),
            canvas
                .output_size()
                .map_err(|e| backend_error("SDL output size", e))?,
        )?;
        let texture_creator = canvas.texture_creator();
        let event_pump = sdl
            .event_pump()
            .map_err(|e| backend_error("SDL event pump", e))?;
        let text_input = crate::surface::sdl_events::NativeTextInput::new(
            &video,
            sdl.event().map_err(|e| backend_error("SDL events", e))?,
        );
        let device = Rc::new(
            Device::new(canvas, texture_creator)
                .map_err(|_| backend_error("SDL renderer info", sdl2::get_error()))?,
        );
        if self.driver.name().is_some_and(|name| device.name() != name) {
            return Err(SdlGpuError::UnsupportedDriver(self.driver));
        }
        let (physical_width, physical_height) = viewport.physical_size();
        device
            .prepare_persistent_target((u32::from(physical_width), u32::from(physical_height)))
            .map_err(|_| backend_error("SDL persistent render target", "target creation failed"))?;
        #[cfg(target_os = "macos")]
        let menu = {
            let canvas = device
                .canvas()
                .map_err(|_| backend_error("SDL access", "renderer unavailable"))?;
            crate::surface::native_menu::SdlMenu::new(
                canvas.window(),
                sdl.event().map_err(|e| backend_error("SDL events", e))?,
            )
            .map_err(|e| backend_error("SDL native menu", e))?
        };
        #[cfg(target_os = "linux")]
        let clipboard = {
            let canvas = device
                .canvas()
                .map_err(|_| backend_error("SDL access", "renderer unavailable"))?;
            let mut clipboard = crate::surface::host_clipboard::linux::Clipboard::default();
            // Attach after fallible target preparation. Both local teardown and
            // Surface field order keep the native window alive until detachment.
            unsafe {
                clipboard.attach_sdl(canvas.window());
            }
            clipboard
        };
        let mut controller =
            crate::surface::sdl_events::SdlWindowController::new(self.window.chrome);
        if let Ok(canvas) = device.canvas() {
            controller.refresh_chrome_metrics(canvas.window());
        }
        Ok(SdlGpuSurface {
            #[cfg(target_os = "macos")]
            menu,
            device,
            #[cfg(not(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "windows",
                target_os = "android"
            )))]
            video,
            _event_pump: event_pump,
            text_input,
            #[cfg(target_os = "linux")]
            clipboard,
            #[cfg(target_os = "android")]
            clipboard: Default::default(),
            viewport,
            size_host: None,
            window_mode_host: None,
            controller,
            needs_redraw: true,
            last_mouse_x: 0,
            last_mouse_y: 0,
            multi: MultiGestureState::default(),
            file_drop: crate::surface::sdl_events::SdlFileDropState::default(),
            pending: alloc::collections::VecDeque::new(),
            geometry_cache_budget: self.geometry_cache_budget,
            texture_cache_budget: self.texture_cache_budget,
        })
    }
}

pub struct SdlGpuSurface {
    size_host: Option<crate::surface::SurfaceSizeHost>,
    window_mode_host: Option<crate::surface::WindowModeHost>,
    controller: crate::surface::sdl_events::SdlWindowController,
    #[cfg(target_os = "macos")]
    menu: Option<crate::surface::native_menu::SdlMenu>,
    #[cfg(target_os = "linux")]
    clipboard: crate::surface::host_clipboard::linux::Clipboard,
    #[cfg(target_os = "android")]
    clipboard: crate::surface::host_clipboard::android::Clipboard,
    device: Rc<Device>,
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "android"
    )))]
    video: sdl2::VideoSubsystem,
    _event_pump: EventPump,
    text_input: crate::surface::sdl_events::NativeTextInput,
    viewport: Viewport,
    needs_redraw: bool,
    last_mouse_x: i32,
    last_mouse_y: i32,
    multi: MultiGestureState,
    file_drop: crate::surface::sdl_events::SdlFileDropState,
    pending: alloc::collections::VecDeque<InputEvent>,
    geometry_cache_budget: Option<usize>,
    texture_cache_budget: Option<usize>,
}

impl SdlGpuSurface {
    /// Creates a windowed OpenGL surface with 4× MSAA and vsync.
    pub fn new(title: &str, width: u16, height: u16) -> Result<Self, SdlGpuError> {
        Self::builder().title(title).size(width, height).build()
    }

    /// Creates a chainable builder for window, driver, MSAA, vsync, and default cache budgets.
    pub fn builder() -> SdlGpuSurfaceBuilder {
        SdlGpuSurfaceBuilder::default()
    }

    fn configure_factory<S>(
        &self,
        mut factory: SdlGpuRendererFactory<S>,
    ) -> SdlGpuRendererFactory<S> {
        if let Some(bytes) = self.geometry_cache_budget {
            factory = factory.geometry_cache_budget(bytes);
        }
        if let Some(bytes) = self.texture_cache_budget {
            factory = factory.texture_cache_budget(bytes);
        }
        factory
    }

    /// The accelerated renderer selected by SDL.
    pub fn renderer_name(&self) -> &'static str {
        self.device.name()
    }

    fn refresh_viewport(&mut self) -> Result<(), SdlGpuError> {
        let canvas = self
            .device
            .canvas()
            .map_err(|_| config::backend_error("SDL access", "renderer is already borrowed"))?;
        let logical = canvas.window().size();
        let mode = crate::surface::sdl_window_mode(canvas.window());
        let physical = canvas
            .output_size()
            .map_err(|e| config::backend_error("SDL output size", e))?;
        if logical.0 == 0 || logical.1 == 0 || physical.0 == 0 || physical.1 == 0 {
            return Ok(());
        }
        self.viewport = config::viewport(logical, physical)?;
        let (physical_width, physical_height) = self.viewport.physical_size();
        self.device
            .prepare_persistent_target((u32::from(physical_width), u32::from(physical_height)))
            .map_err(|_| {
                config::backend_error("SDL persistent render target", "target creation failed")
            })?;
        if let Some(host) = &self.size_host {
            let size = self.viewport.logical_size();
            host.observe_size(size.0, size.1);
        }
        if let Some(host) = &self.window_mode_host {
            host.observe_mode(mode);
        }
        Ok(())
    }

    fn service_size_request(&mut self) {
        let Some(request) = self
            .size_host
            .as_ref()
            .and_then(crate::surface::SurfaceSizeHost::take_request)
        else {
            return;
        };
        if self
            .device
            .canvas()
            .is_ok_and(|canvas| canvas.window().is_minimized())
        {
            self.size_host.as_ref().unwrap().defer(request);
            return;
        }
        let result = self
            .device
            .canvas()
            .map_err(|_| crate::surface::SurfaceSizeError::Backend)
            .and_then(|mut canvas| {
                crate::surface::sdl_size::request(canvas.window_mut(), request.size())
            });
        let result = result.and_then(|_| {
            self.refresh_viewport()
                .map_err(|_| crate::surface::SurfaceSizeError::Backend)?;
            self.needs_redraw = true;
            Ok(self.viewport.logical_size())
        });
        self.size_host.as_ref().unwrap().complete(request, result);
    }

    fn service_window_mode_request(&mut self) {
        let Some(request) = self
            .window_mode_host
            .as_ref()
            .and_then(crate::surface::WindowModeHost::take_request)
        else {
            if let Some(host) = &self.window_mode_host
                && let Ok(canvas) = self.device.canvas()
            {
                host.observe_mode(crate::surface::sdl_window_mode(canvas.window()));
            }
            return;
        };
        let (result, observed_on_err) = match self
            .device
            .canvas()
            .map_err(|_| crate::surface::WindowModeError::Backend)
            .and_then(|mut canvas| {
                crate::surface::apply_sdl_window_mode(canvas.window_mut(), request.mode())
            }) {
            Ok(actual) => match self.refresh_viewport() {
                Ok(()) => {
                    self.needs_redraw = true;
                    (Ok(actual), None)
                }
                Err(_) => (Err(crate::surface::WindowModeError::Backend), Some(actual)),
            },
            Err(error) => (Err(error), None),
        };
        if let Ok(canvas) = self.device.canvas() {
            self.controller.sync_state(canvas.window());
        }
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

#[cfg(feature = "sync")]
impl Drop for SdlGpuSurface {
    fn drop(&mut self) {
        self.device.abort_frame();
        if self.device.close_targets().is_err() {
            self.device.poison();
        }
    }
}

impl Surface for SdlGpuSurface {
    fn size_control(&mut self) -> Option<crate::surface::SurfaceSizeControl> {
        let supported = {
            let canvas = self.device.canvas().ok()?;
            crate::surface::sdl_size::supported(canvas.window())
        };
        if !supported {
            return None;
        }
        let size = self.viewport.logical_size();
        Some(
            self.size_host
                .get_or_insert_with(|| crate::surface::SurfaceSizeHost::new(size.0, size.1))
                .control(),
        )
    }

    fn window_mode_control(&mut self) -> Option<crate::surface::WindowModeControl> {
        let mode = {
            let canvas = self.device.canvas().ok()?;
            crate::surface::sdl_window_mode(canvas.window())
        };
        Some(
            self.window_mode_host
                .get_or_insert_with(|| crate::surface::WindowModeHost::new(mode))
                .control(),
        )
    }

    fn window_control(&mut self) -> Option<crate::surface::WindowControl> {
        let canvas = self.device.canvas().ok()?;
        Some(self.controller.window_control(canvas.window()))
    }

    fn window_chrome_insets(&self) -> crate::surface::WindowChromeInsets {
        self.controller.chrome_insets()
    }

    fn screen_radius(&self) -> Fixed {
        self.controller.screen_radius()
    }

    fn color_scheme(&self) -> Option<crate::ui::ColorScheme> {
        self.controller.color_scheme()
    }

    fn set_window_theme(&mut self, scheme: Option<crate::ui::ColorScheme>) {
        if let Ok(canvas) = self.device.canvas() {
            self.controller.set_window_theme(canvas.window(), scheme);
        }
    }

    fn safe_area_insets(&self) -> crate::surface::SafeAreaInsets {
        crate::surface::SafeAreaInsets::ZERO
    }

    fn service_user_gesture(&mut self) {
        if let Ok(mut canvas) = self.device.canvas() {
            self.controller.service_window_control(canvas.window_mut());
        }
    }

    fn set_cursor(&mut self, cursor: crate::surface::CursorIcon) {
        self.controller.set_cursor(cursor);
    }

    fn frame_end(&mut self) -> Result<(), RenderError> {
        if let Ok(mut canvas) = self.device.canvas() {
            self.controller.service_window_control(canvas.window_mut());
        }
        self.service_window_mode_request();
        #[cfg(feature = "sync")]
        self.device.collect_targets()?;
        Ok(())
    }
    fn display_info(&self) -> DisplayInfo {
        let (lw, lh) = self.viewport.logical_size();
        DisplayInfo::new(lw, lh, self.viewport.scale(), ColorFormat::RGBA8888)
    }

    fn physical_size(&self) -> (u32, u32) {
        let (width, height) = self.viewport.physical_size();
        (u32::from(width), u32::from(height))
    }

    fn viewport(&self) -> Viewport {
        self.viewport
    }

    fn flush(&mut self, _area: PhysicalRect) -> Result<(), crate::render::RenderError> {
        Ok(())
    }

    fn end_flush(&mut self) -> Result<(), crate::render::RenderError> {
        self.device.finish_frame()?;
        let mut canvas = self.device.canvas()?;
        let submission = crate::core::perf::submission("sdl.queue.submit");
        let result = {
            // Submit the completed frame before presentation without forcing GPU idle.
            // The renderer is owned by the live canvas borrow.
            unsafe { target_state::checked(sdl2_sys::SDL_RenderFlush(canvas.raw())) }
        };
        submission.finish(if result.is_ok() {
            crate::core::perf::SubmissionOutcome::Issued
        } else {
            crate::core::perf::SubmissionOutcome::Failed
        });
        result?;
        let submission = crate::core::perf::submission("sdl.present");
        canvas.present();
        submission.finish(crate::core::perf::SubmissionOutcome::Issued);
        self.needs_redraw = false;
        Ok(())
    }

    fn abort_flush(&mut self) {
        self.device.abort_frame();
        self.needs_redraw = true;
    }

    fn needs_redraw(&self) -> bool {
        self.needs_redraw
    }

    fn begin_flush(&mut self) -> Result<(), crate::render::RenderError> {
        let (logical, (width, height)) = {
            let canvas = self.device.canvas()?;
            let (width, height) = canvas
                .output_size()
                .map_err(|_| crate::render::RenderError::BackendFailure)?;
            if canvas.window().is_minimized() || width == 0 || height == 0 {
                return Err(crate::render::RenderError::SurfaceUnavailable);
            }
            (canvas.window().size(), (width, height))
        };
        let viewport =
            config::viewport(logical, (width, height)).map_err(|_| RenderError::InvalidGeometry)?;
        if viewport != self.viewport {
            // A resize can precede its input event. Do not apply an old damage
            // plan to newly allocated storage; let App prepare the new viewport.
            self.viewport = viewport;
            self.needs_redraw = true;
            return Err(RenderError::SurfaceUnavailable);
        }
        self.device.prepare_persistent_target((width, height))?;
        self.device.begin_frame()?;
        Ok(())
    }

    fn set_text_input(&mut self, state: Option<crate::ui::text_input::TextInputState>) {
        self.text_input.set_mapped(state, |rect| {
            sdl2::rect::Rect::new(
                rect.x.to_int(),
                rect.y.to_int(),
                rect.w.to_int().max(1) as u32,
                rect.h.to_int().max(1) as u32,
            )
        });
    }

    fn write_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardWrite,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        #[cfg(target_os = "linux")]
        {
            let Ok(canvas) = self.device.canvas() else {
                return crate::ui::clipboard::ClipboardDispatch::Complete(
                    request.complete(Err(crate::ui::clipboard::ClipboardError::Unavailable)),
                );
            };
            if crate::surface::host_clipboard::linux::is_native(canvas.window()) {
                return self.clipboard.write(canvas.window(), request);
            }
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            crate::surface::host_clipboard::write(request)
        }
        #[cfg(target_os = "windows")]
        {
            let Ok(canvas) = self.device.canvas() else {
                return crate::ui::clipboard::ClipboardDispatch::Complete(
                    request.complete(Err(crate::ui::clipboard::ClipboardError::Unavailable)),
                );
            };
            crate::surface::host_clipboard::write(canvas.window(), request)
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
            crate::surface::sdl_events::write_clipboard(&self.video, request)
        }
    }

    fn read_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardRead,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        #[cfg(target_os = "linux")]
        {
            let Ok(canvas) = self.device.canvas() else {
                return crate::ui::clipboard::ClipboardDispatch::Complete(
                    request.complete(Err(crate::ui::clipboard::ClipboardError::Unavailable)),
                );
            };
            if crate::surface::host_clipboard::linux::is_native(canvas.window()) {
                return self.clipboard.read(canvas.window(), request);
            }
        }
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
        {
            crate::surface::host_clipboard::read(request)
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
            crate::surface::sdl_events::read_clipboard(&self.video, request)
        }
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        if let Ok(mut canvas) = self.device.canvas() {
            self.controller.service_window_control(canvas.window_mut());
        }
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
            let event = crate::surface::sdl_events::poll();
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
                Event::RenderTargetsReset { .. } | Event::RenderDeviceReset { .. } => {
                    self.needs_redraw = true;
                    self.device.invalidate();
                }
                event @ (Event::KeyDown { .. } | Event::KeyUp { .. }) => {
                    if let Some(input) = self.text_input.keyboard_input(&event) {
                        self.pending.push_back(input);
                    }
                }
                Event::MouseButtonDown {
                    mouse_btn, x, y, ..
                } => {
                    if let Some(button) = crate::surface::sdl_events::mouse_button(mouse_btn) {
                        self.pending.push_back(InputEvent::PointerDown {
                            kind: crate::input::event::input::PointerKind::Mouse,
                            id: 0,
                            button,
                            x: x.into(),
                            y: y.into(),
                        });
                    }
                }
                Event::MouseButtonUp {
                    mouse_btn, x, y, ..
                } => {
                    if let Some(button) = crate::surface::sdl_events::mouse_button(mouse_btn) {
                        self.pending.push_back(InputEvent::PointerUp {
                            kind: crate::input::event::input::PointerKind::Mouse,
                            id: 0,
                            button,
                            x: x.into(),
                            y: y.into(),
                        });
                    }
                }
                Event::MouseMotion { x, y, .. } => {
                    self.last_mouse_x = x;
                    self.last_mouse_y = y;
                    self.pending.push_back(InputEvent::PointerMove {
                        kind: crate::input::event::input::PointerKind::Mouse,
                        id: 0,
                        x: x.into(),
                        y: y.into(),
                    });
                }
                Event::MouseWheel {
                    precise_x,
                    precise_y,
                    ..
                } => {
                    self.pending
                        .push_back(crate::surface::sdl_events::wheel_input(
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
                    let (width, height) = self.viewport.logical_size();
                    let win_w = f32::from(width);
                    let win_h = f32::from(height);
                    let cx = x * win_w;
                    let cy = y * win_h;
                    self.handle_multi_gesture(cx, cy, d_theta, d_dist, win_w, win_h);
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
                    use sdl2::event::WindowEvent;
                    if let Ok(canvas) = self.device.canvas() {
                        self.controller.on_window_event(canvas.window(), win_event);
                    }
                    if matches!(
                        win_event,
                        WindowEvent::Exposed
                            | WindowEvent::Restored
                            | WindowEvent::Shown
                            | WindowEvent::SizeChanged(..)
                            | WindowEvent::Resized(..)
                            | WindowEvent::DisplayChanged(..)
                    ) {
                        self.needs_redraw = true;
                    }
                    if matches!(
                        win_event,
                        WindowEvent::SizeChanged(..)
                            | WindowEvent::Resized(..)
                            | WindowEvent::DisplayChanged(..)
                            | WindowEvent::Restored
                            | WindowEvent::Shown
                    ) && let Err(error) = self.refresh_viewport()
                    {
                        crate::warn!("SDL GPU geometry update failed: {error}");
                        return Some(InputEvent::Quit);
                    }
                    if let Some(input) = crate::surface::sdl_events::pointer_window_input(win_event)
                        .or_else(|| crate::surface::sdl_events::host_window_input(win_event))
                    {
                        self.pending.push_back(input);
                    }
                }
                event @ (Event::DropBegin { .. }
                | Event::DropFile { .. }
                | Event::DropComplete { .. }) => {
                    if let Some(input) = self.file_drop.translate(
                        &event,
                        Fixed::from_int(self.last_mouse_x),
                        Fixed::from_int(self.last_mouse_y),
                    ) {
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

    fn redraw_strategy(&self) -> crate::surface::RedrawStrategy {
        crate::surface::RedrawStrategy::BoundingBox
    }

    fn persistence(&self) -> crate::surface::BackbufferPersistence {
        if self.device.has_persistent_target() {
            crate::surface::BackbufferPersistence::Persistent
        } else {
            crate::surface::BackbufferPersistence::Transient
        }
    }
}

// NOTE: no `impl FramebufferAccess for SdlGpuSurface` — by design.

impl DefaultRenderer for SdlGpuSurface {
    type Factory = SdlGpuRendererFactory<Box<[u8]>>;

    fn default_renderer(&self) -> Self::Factory {
        self.configure_factory(SdlGpuRendererFactory::new())
    }
}

impl ProjectiveFallbackSurface for SdlGpuSurface {
    type FallbackFactory<S>
        = SdlGpuRendererFactory<S>
    where
        S: AsRef<[u8]> + AsMut<[u8]>;

    fn projective_fallback_renderer<S: AsRef<[u8]> + AsMut<[u8]>>(
        &self,
        fallback: ProjectiveFallback<S>,
    ) -> Self::FallbackFactory<S> {
        self.configure_factory(SdlGpuRendererFactory::new().projective_fallback(fallback))
    }
}

pub struct SdlGpuRendererFactory<S = Box<[u8]>> {
    projective_fallback: Option<ProjectiveFallback<S>>,
    tessellator: TessellationCache,
    stroke_scratch: StrokeScratch,
    texture_cache: Option<TextureCache>,
    label_cache: Option<LabelCache>,
    texture_cache_budget: usize,
}

impl SdlGpuRendererFactory<Box<[u8]>> {
    pub fn new() -> Self {
        Self {
            projective_fallback: None,
            tessellator: TessellationCache::new(),
            stroke_scratch: StrokeScratch::new(),
            texture_cache: None,
            label_cache: None,
            texture_cache_budget: texture_cache::DEFAULT_BUDGET,
        }
    }

    /// Supply one fixed workspace shared by destination edits and native offscreen target production.
    ///
    /// Native target planning requires this workspace to cover the complete physical target, including row alignment. The workspace is retained by the factory and reused across targets; its storage is separate from the App's offscreen output budget. Targets larger than the configured capacity remain eligible for software production through the output planner.
    ///
    /// Configure storage once for the largest intended physical target:
    ///
    /// ```
    /// use mirui::render::{PlaneLayout, ProjectiveFallback};
    /// use mirui::render::texture::ColorFormat;
    /// use mirui::surface::sdl_gpu::SdlGpuRendererFactory;
    ///
    /// let layout = PlaneLayout::packed(640, 480, ColorFormat::RGBA8888).unwrap();
    /// let factory = SdlGpuRendererFactory::new().projective_fallback(
    ///     ProjectiveFallback::new(vec![0; layout.required_bytes()])
    /// );
    /// # let _ = factory;
    /// ```
    pub fn projective_fallback<S>(
        self,
        fallback: ProjectiveFallback<S>,
    ) -> SdlGpuRendererFactory<S> {
        SdlGpuRendererFactory {
            projective_fallback: Some(fallback),
            tessellator: self.tessellator,
            stroke_scratch: self.stroke_scratch,
            texture_cache: self.texture_cache,
            label_cache: self.label_cache,
            texture_cache_budget: self.texture_cache_budget,
        }
    }
}

impl<S> SdlGpuRendererFactory<S> {
    /// Limits retained path signatures and tessellated meshes. Defaults to 1 MiB; zero disables retention.
    pub fn geometry_cache_budget(mut self, bytes: usize) -> Self {
        self.tessellator.geometry = super::tessellation::geometry::GeometryCache::new(bytes);
        self
    }

    /// Limits retained image uploads and generated gradient palettes in estimated bytes. Zero disables retention.
    /// Defaults to 16 MiB; entries are allocated only when used.
    pub fn texture_cache_budget(mut self, bytes: usize) -> Self {
        self.texture_cache = None;
        self.texture_cache_budget = bytes;
        self
    }
}

impl Default for SdlGpuRendererFactory<Box<[u8]>> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> FullFrameFactory<SdlGpuSurface> for SdlGpuRendererFactory<S> {
    type Renderer<'a>
        = SdlGpuRenderer<'a, S>
    where
        Self: 'a;

    fn make<'a>(
        &'a mut self,
        backend: &'a mut SdlGpuSurface,
        transform: &Viewport,
    ) -> SdlGpuRenderer<'a, S> {
        let viewport = *transform;
        #[cfg(feature = "sync")]
        let failure = backend.device.collect_targets().err();
        #[cfg(not(feature = "sync"))]
        let failure = None;
        if self
            .texture_cache
            .as_ref()
            .is_none_or(|cache| !cache.matches(&backend.device))
        {
            self.texture_cache = Some(TextureCache::new(
                Rc::clone(&backend.device),
                self.texture_cache_budget,
            ));
        }
        if self
            .label_cache
            .as_ref()
            .is_none_or(|cache| !cache.matches(&backend.device))
        {
            self.label_cache = Some(LabelCache::new(Rc::clone(&backend.device)));
        }
        SdlGpuRenderer {
            device: &backend.device,
            label_cache: self.label_cache.as_mut().expect("prepared label cache"),
            tessellator: &mut self.tessellator,
            texture_cache: self.texture_cache.as_mut().expect("prepared texture cache"),
            projective_fallback: self.projective_fallback.as_mut(),
            stroke_scratch: &mut self.stroke_scratch,
            viewport,
            failure,
            physical_clip: None,
            native_target: backend.device.persistent_frame_active(),
        }
    }
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> RendererFactory<SdlGpuSurface> for SdlGpuRendererFactory<S> {
    fn present_frame(
        &mut self,
        flush: ActiveFlush<'_, SdlGpuSurface>,
        viewport: &Viewport,
        plan: &crate::ui::dirty::DirtyRegions,
        physical: &[PhysicalRect],
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
    ) -> Result<PresentTimings, PresentError> {
        present_full_frame(self, flush, viewport, plan, physical, clock_ns, paint)
    }

    fn snapshot_frame<R>(
        &mut self,
        flush: ActiveFlush<'_, SdlGpuSurface>,
        viewport: &Viewport,
        plan: &crate::ui::dirty::DirtyRegions,
        area: PhysicalRect,
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
        readback: impl FnOnce(&mut dyn Renderer, &Viewport) -> Result<R, RenderError>,
    ) -> Result<(PresentTimings, Result<R, RenderError>), PresentError> {
        snapshot_full_frame(self, flush, viewport, plan, area, clock_ns, paint, readback)
    }

    fn trim_memory(&mut self) {
        self.texture_cache = None;
        self.label_cache = None;
        let budget = self.tessellator.geometry.budget;
        self.tessellator = TessellationCache::new();
        self.tessellator.geometry = super::tessellation::geometry::GeometryCache::new(budget);
        self.stroke_scratch = StrokeScratch::new();
    }

    fn visit_caches(&self, visit: &mut dyn FnMut(&'static str, &dyn CacheInspect)) {
        if let Some(cache) = &self.texture_cache {
            visit("sdl_gpu/texture", cache.inspect());
        }
        if let Some(cache) = &self.label_cache {
            visit("sdl_gpu/label", cache.as_inspect());
            visit("sdl_gpu/glyph_surface", cache.scalar_inspect());
        }
        visit("sdl_gpu/geometry", self.tessellator.geometry.inspect());
    }
}

pub struct SdlGpuRenderer<'a, S = Box<[u8]>> {
    device: &'a Rc<Device>,
    label_cache: &'a mut LabelCache,
    tessellator: &'a mut TessellationCache,
    texture_cache: &'a mut TextureCache,
    projective_fallback: Option<&'a mut ProjectiveFallback<S>>,
    stroke_scratch: &'a mut StrokeScratch,
    viewport: Viewport,
    failure: Option<RenderError>,
    physical_clip: Option<crate::types::PhysicalRect>,
    native_target: bool,
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> SdlGpuRenderer<'_, S> {
    fn physical_draw_clip(&self, clip: Rect) -> Rect {
        crate::render::renderer::constrain_physical_clip(
            self.viewport.rect_to_physical(clip),
            self.physical_clip,
        )
    }

    fn target_alpha(&self) -> crate::render::TargetAlpha {
        if self.native_target {
            crate::render::TargetAlpha::Premultiplied
        } else {
            crate::render::TargetAlpha::Straight
        }
    }

    fn physical_clip_rect(&self, src: &Rect) -> Option<PhysicalRect> {
        let (pw, ph) = self.viewport.physical_size();
        let rect = self
            .viewport
            .physical_rect_in(*src, u32::from(pw), u32::from(ph))?;
        match self.physical_clip {
            Some(clip) => rect.intersection(clip),
            None => Some(rect),
        }
    }

    pub(super) fn submit_geometry(&mut self, phys_clip: &Rect, needs_blend: bool) {
        if self.tessellator.indices.is_empty() {
            return;
        }
        let Some(clip_rect) = sdl_pixel_rect(phys_clip, phys_clip) else {
            return;
        };
        let mut canvas = match self.device.canvas() {
            Ok(canvas) => canvas,
            Err(error) => {
                self.failure.get_or_insert(error);
                return;
            }
        };
        canvas.set_clip_rect(clip_rect);
        canvas.set_blend_mode(if needs_blend {
            sdl2::render::BlendMode::BLEND
        } else {
            sdl2::render::BlendMode::NONE
        });

        let verts = &self.tessellator.verts;
        let indices = &self.tessellator.indices;
        if let Err(error) = draw_geometry(&mut canvas, None, verts, Some(indices)) {
            self.failure.get_or_insert(error);
        }
        self.device.finish_draw(&mut canvas);
    }

    fn draw_projective_plan(
        &mut self,
        plan: ProjectiveFallbackPlan,
        command: &DrawCommand,
        projective: &Transform3D,
    ) -> Result<(), RenderError> {
        if plan.width() == 0 || plan.height() == 0 {
            return Ok(());
        }
        let alpha = self.target_alpha();
        let fallback = self
            .projective_fallback
            .as_deref_mut()
            .ok_or(ProjectiveDrawError::MissingFallbackStorage)?;
        let requirements = fallback.requirements();
        readback::edit(
            self.device,
            plan.region(),
            fallback.target_mut(plan),
            alpha,
            &mut |texture| {
                let mut pixels = texture.pixels_mut()?;
                ProjectiveFallback::borrowed_with(pixels.bytes_mut(), requirements)
                    .map_err(|_| RenderError::InvalidGeometry)?
                    .render(plan, command, projective, self.viewport)
            },
        )
    }
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> SdlGpuRenderer<'_, S> {
    fn needs_blit_fallback(request: &DrawRequest<'_, '_>, native_target: bool) -> bool {
        match request.command {
            DrawCommand::Blit {
                quad,
                radius,
                composite,
                transform,
                ..
            } => {
                if *radius > Fixed::ZERO
                    || (native_target && *composite != CompositeMode::SourceOver)
                {
                    return true;
                }
                match quad {
                    Some(q) => {
                        let x0 = Fixed64::from_fixed(q[0].x) + Fixed64::from_fixed(q[2].x);
                        let x1 = Fixed64::from_fixed(q[1].x) + Fixed64::from_fixed(q[3].x);
                        let y0 = Fixed64::from_fixed(q[0].y) + Fixed64::from_fixed(q[2].y);
                        let y1 = Fixed64::from_fixed(q[1].y) + Fixed64::from_fixed(q[3].y);
                        *composite != CompositeMode::SourceOver || x0 != x1 || y0 != y1
                    }
                    None => {
                        !matches!(
                            composite,
                            CompositeMode::SourceOver
                                | CompositeMode::Add
                                | CompositeMode::Multiply
                        ) || !matches!(
                            transform.classify(),
                            crate::types::TransformClass::Identity
                                | crate::types::TransformClass::Translate
                        )
                    }
                }
            }
            _ => false,
        }
    }

    fn needs_paint_fallback(&self, request: &DrawRequest<'_, '_>) -> bool {
        matches!(
            request.command,
            DrawCommand::FillPath {
                paint: Paint::LinearGradient(_) | Paint::RadialGradient(_),
                ..
            } | DrawCommand::StrokePath {
                paint: Paint::LinearGradient(_) | Paint::RadialGradient(_),
                ..
            }
        ) && gradient::linear(request, self.viewport).is_none()
            && !gradient::radial::plan(request, self.viewport)
                .is_some_and(|plan| self.texture_cache.radial_fits(&plan.key))
    }

    fn needs_geometry_fallback(request: &DrawRequest<'_, '_>) -> bool {
        crate::render::projective_fallback::transformed_stroke(request)
            || (matches!(
                request.command,
                DrawCommand::Fill { quad: None, .. } | DrawCommand::Border { quad: None, .. }
            ) && !matches!(
                request.command.transform().classify(),
                crate::types::TransformClass::Identity | crate::types::TransformClass::Translate
            ))
    }

    fn classify_request(request: &DrawRequest<'_, '_>) -> Result<(), RenderError> {
        use crate::types::TransformClass;

        request.validate_texture()?;
        let projected = !request.projective.is_identity();
        match request.command {
            DrawCommand::PushClip { .. } | DrawCommand::PopClip => {
                return Err(RenderError::Unsupported(RenderFeature::PathClip));
            }
            _ => {}
        }
        if projected {
            return Ok(());
        }
        let supports_affine = match request.command {
            DrawCommand::Fill { quad, .. }
            | DrawCommand::Border { quad, .. }
            | DrawCommand::Blit { quad, .. } => quad.is_some(),
            DrawCommand::FillPath { .. }
            | DrawCommand::StrokePath { .. }
            | DrawCommand::Line { .. }
            | DrawCommand::Arc { .. }
            | DrawCommand::GlyphRun { .. }
            | DrawCommand::PosedGlyphRun { .. } => true,
            _ => false,
        };
        if !supports_affine
            && !Self::needs_blit_fallback(request, false)
            && !Self::needs_geometry_fallback(request)
            && !matches!(
                request.command.transform().classify(),
                TransformClass::Identity | TransformClass::Translate
            )
        {
            return Err(RenderError::Unsupported(RenderFeature::AffineGeometry));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sdl_gpu/route_tests.rs"]
mod route_tests;

impl<S: AsRef<[u8]> + AsMut<[u8]>> SdlGpuRenderer<'_, S> {
    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        request.validate_projection()?;
        request.validate_texture()?;
        request.validate_write_boundary(self.viewport)?;
        if let DrawCommand::ApplyBlur { alpha, region } = request.command {
            if !request.projective.is_identity() {
                return Err(RenderError::Unsupported(RenderFeature::ProjectiveGeometry));
            }
            if *alpha <= Fixed::ZERO || *alpha >= Fixed::ONE {
                return Ok(RenderRoute::Native);
            }
            let fallback = self.projective_fallback.as_ref();
            return RenderRoute::target_readback(
                self.physical_clip_rect(region),
                fallback.as_ref().map(|f| f.capacity()),
                PlaneRequirements::CPU,
            );
        }
        Self::classify_request(request)?;
        let paint_fallback = self.needs_paint_fallback(request);
        if request.projective.is_identity()
            && !Self::needs_blit_fallback(request, self.native_target)
            && !paint_fallback
            && !Self::needs_geometry_fallback(request)
        {
            return Ok(RenderRoute::Native);
        }
        let fallback = self
            .projective_fallback
            .as_deref()
            .ok_or(RenderError::MissingWorkspace)?;
        let plan = fallback
            .plan(
                request.command,
                &request.clip,
                &request.projective,
                self.viewport,
            )
            .map_err(RenderError::from)?;
        Ok(RenderRoute::ExactFallback(plan.region()))
    }

    fn submit_routed(
        &mut self,
        request: &DrawRequest<'_, '_>,
        route: RenderRoute,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) -> Result<(), RenderError> {
        let saved = self.physical_clip;
        request.validate_write_boundary(self.viewport)?;
        self.physical_clip = request.physical_clip;
        let result = request
            .clip_route(route)
            .and_then(|route| self.submit_clipped(request, route, source));
        self.physical_clip = saved;
        result
    }

    fn submit_clipped(
        &mut self,
        request: &DrawRequest<'_, '_>,
        route: RenderRoute,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) -> Result<(), RenderError> {
        self.device.check()?;
        if let Some(error) = self.failure {
            return Err(error);
        }
        request.validate_projection()?;
        request.validate_texture()?;
        if let DrawCommand::ApplyBlur { alpha, region } = request.command {
            return self.blur_target_region(*alpha, region);
        }
        Self::classify_request(request)?;
        let paint_fallback = self.needs_paint_fallback(request);
        let needs_fallback = !request.projective.is_identity()
            || Self::needs_blit_fallback(request, self.native_target)
            || paint_fallback
            || Self::needs_geometry_fallback(request);
        if !needs_fallback {
            if route != RenderRoute::Native {
                return Err(RenderError::InvalidGeometry);
            }
            if gradient::linear(request, self.viewport).is_some() {
                return self.linear_gradient(request);
            }
            if gradient::radial::plan(request, self.viewport).is_some() {
                return self.radial_gradient(request);
            }
            self.draw(request.command, &request.clip, source);
            return if let Some(error) = self.failure {
                Err(error)
            } else {
                Ok(())
            };
        }
        let RenderRoute::ExactFallback(region) = route else {
            return Err(RenderError::InvalidGeometry);
        };
        let fallback = self
            .projective_fallback
            .as_deref()
            .ok_or(RenderError::MissingWorkspace)?;
        if region.required_bytes() > fallback.capacity() {
            return Err(RenderError::InsufficientWorkspace {
                required_bytes: region.required_bytes(),
                capacity_bytes: fallback.capacity(),
            });
        }
        let requirements = self
            .projective_fallback
            .as_ref()
            .map(|fallback| fallback.requirements())
            .ok_or(RenderError::MissingWorkspace)?;
        let plan = ProjectiveFallbackPlan::from_region(region, self.viewport, requirements)
            .map_err(RenderError::from)?;
        self.draw_projective_plan(plan, request.command, &request.projective)
    }

    fn output_scale(&self) -> Fixed {
        self.viewport.scale()
    }

    fn draw(
        &mut self,
        cmd: &DrawCommand,
        clip: &Rect,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) {
        if self.failure.is_some() {
            return;
        }
        use crate::types::TransformClass;

        // Explicit leaf quads short-circuit before affine dispatch.
        match cmd {
            DrawCommand::PushClip { .. } | DrawCommand::PopClip | DrawCommand::ApplyBlur { .. } => {
            }
            DrawCommand::Fill {
                quad: Some(q),
                radius,
                color,
                opa,
                ..
            } => {
                self.fill_quad_inner(q, *radius, color, *opa, clip);
                return;
            }
            DrawCommand::Border {
                quad: Some(q),
                width,
                radius,
                color,
                opa,
                ..
            } => {
                self.stroke_quad_inner(q, *width, *radius, color, *opa, clip);
                return;
            }
            DrawCommand::Blit {
                quad: Some(q),
                texture,
                src_rect,
                opa,
                ..
            } => {
                let resolved = texture.resolve_src_rect(*src_rect);
                self.blit_quad_inner(texture, &resolved, q, clip, *opa, source);
                return;
            }
            DrawCommand::FillPath {
                path,
                transform,
                paint,
                opa,
                fill_rule,
                ..
            } => {
                let color = paint_color(paint);
                self.fill_path_transformed_inner(path, clip, transform, &color, *opa, *fill_rule);
                return;
            }
            DrawCommand::GlyphRun {
                pos,
                glyphs,
                font,
                transform,
                color,
                style,
                opa,
            } => {
                self.draw_glyph_run_inner(label::GlyphRunDraw {
                    pos,
                    glyphs,
                    font,
                    transform,
                    clip,
                    color,
                    opacity: style.effective_opa(*opa),
                });
                if !style.is_plain() {
                    let is_affine = !matches!(
                        transform.classify(),
                        TransformClass::Identity | TransformClass::Translate
                    );
                    crate::render::text_style::for_each_glyph_decoration(
                        *pos,
                        glyphs,
                        font,
                        *color,
                        *opa,
                        *style,
                        |dec| match dec {
                            crate::render::text_style::GlyphDecoration::Rect {
                                rect,
                                color,
                                opa,
                            } => {
                                if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
                                    return;
                                }
                                let cmd = DrawCommand::Fill {
                                    area: rect,
                                    transform: *transform,
                                    quad: is_affine.then(|| transform.apply_rect(rect)),
                                    color,
                                    radius: Fixed::ZERO,
                                    opa,
                                };
                                self.draw(&cmd, clip, None);
                            }
                            crate::render::text_style::GlyphDecoration::Line {
                                p1,
                                p2,
                                width,
                                color,
                                opa,
                            } => {
                                let cmds = [PathCmd::MoveTo(p1), PathCmd::LineTo(p2)];
                                self.stroke_path_styled_inner(
                                    &cmds,
                                    clip,
                                    transform,
                                    StrokeSpec {
                                        width,
                                        cap: crate::render::raster::LineCap::Butt,
                                        join: crate::render::raster::LineJoin::Miter,
                                        miter_limit: Fixed::from_int(4),
                                        dash: &[],
                                        dash_scale: Fixed::ONE,
                                    },
                                    &color,
                                    opa,
                                );
                            }
                        },
                    );
                }
                return;
            }
            DrawCommand::Line {
                p1,
                p2,
                transform,
                color,
                width,
                opa,
            } if !matches!(
                transform.classify(),
                TransformClass::Identity | TransformClass::Translate
            ) =>
            {
                let cmds = [PathCmd::MoveTo(*p1), PathCmd::LineTo(*p2)];
                self.stroke_path_styled_inner(
                    &cmds,
                    clip,
                    transform,
                    StrokeSpec {
                        width: *width,
                        cap: crate::render::raster::LineCap::Butt,
                        join: crate::render::raster::LineJoin::Miter,
                        miter_limit: Fixed::from_int(4),
                        dash: &[],
                        dash_scale: Fixed::ONE,
                    },
                    color,
                    *opa,
                );
                return;
            }
            DrawCommand::Arc {
                center,
                transform,
                radius,
                start_angle,
                end_angle,
                color,
                width,
                opa,
            } if !matches!(
                transform.classify(),
                TransformClass::Identity | TransformClass::Translate
            ) =>
            {
                let path = Path::arc(*center, *radius, *start_angle, *end_angle);
                self.stroke_path_styled_inner(
                    path.commands(),
                    clip,
                    transform,
                    StrokeSpec {
                        width: *width,
                        cap: crate::render::raster::LineCap::Butt,
                        join: crate::render::raster::LineJoin::Miter,
                        miter_limit: Fixed::from_int(4),
                        dash: &[],
                        dash_scale: Fixed::ONE,
                    },
                    color,
                    *opa,
                );
                return;
            }
            DrawCommand::PosedGlyphRun {
                pos,
                glyphs,
                font,
                transform,
                color,
                style,
                opa,
            } => {
                self.draw_posed_glyph_run_inner(label::PosedGlyphRunDraw {
                    pos,
                    glyphs: glyphs.glyphs(),
                    frames: glyphs.frames(),
                    font,
                    transform,
                    clip,
                    color,
                    opacity: style.effective_opa(*opa),
                });
                return;
            }
            DrawCommand::StrokePath {
                path,
                transform,
                paint,
                width,
                opa,
                line_cap,
                line_join,
                miter_limit,
                dash,
            } => {
                let color = paint_color(paint);
                self.stroke_path_styled_inner(
                    path.commands(),
                    clip,
                    transform,
                    StrokeSpec {
                        width: *width,
                        cap: *line_cap,
                        join: *line_join,
                        miter_limit: *miter_limit,
                        dash,
                        dash_scale: Fixed::ONE,
                    },
                    &color,
                    *opa,
                );
                return;
            }
            _ => {}
        }

        let tf = cmd.transform();
        let (tx, ty) = match tf.classify() {
            TransformClass::Identity => (Fixed::ZERO, Fixed::ZERO),
            TransformClass::Translate => (tf.tx, tf.ty),
            _ => unimplemented!(
                "sdl_gpu backend: transform class {:?} not yet handled",
                tf.classify()
            ),
        };
        match cmd {
            DrawCommand::PushClip { .. } | DrawCommand::PopClip | DrawCommand::ApplyBlur { .. } => {
            }
            DrawCommand::Fill {
                area,
                color,
                radius,
                opa,
                ..
            } => {
                let area = offset_rect(area, tx, ty);
                self.fill_rect(&area, clip, color, *radius, *opa)
            }
            DrawCommand::Border {
                area,
                color,
                width,
                radius,
                opa,
                ..
            } => {
                let area = offset_rect(area, tx, ty);
                self.stroke_rect(&area, clip, *width, color, *radius, *opa)
            }
            DrawCommand::Line {
                p1,
                p2,
                color,
                width,
                opa,
                ..
            } => {
                let p1 = offset_point(p1, tx, ty);
                let p2 = offset_point(p2, tx, ty);
                self.draw_line(p1, p2, clip, *width, color, *opa)
            }
            DrawCommand::Blit {
                pos,
                size,
                texture,
                src_rect,
                opa,
                radius,
                composite,
                ..
            } => {
                if *radius != Fixed::ZERO {
                    unimplemented!(
                        "sdl_gpu backend: Blit.radius mask not implemented; use SwRenderer",
                    );
                }
                let src_rect = texture.resolve_src_rect(*src_rect);
                let pos = offset_point(pos, tx, ty);
                self.blit_inner(
                    texture, &src_rect, pos, *size, clip, *opa, *composite, source,
                );
            }
            DrawCommand::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                color,
                width,
                opa,
                ..
            } => {
                let center = offset_point(center, tx, ty);
                self.draw_arc(
                    center,
                    *radius,
                    *start_angle,
                    *end_angle,
                    clip,
                    *width,
                    color,
                    *opa,
                )
            }
            DrawCommand::GlyphRun { .. } | DrawCommand::PosedGlyphRun { .. } => {
                unreachable!("glyph runs return before dispatch")
            }
            DrawCommand::FillPath {
                path,
                paint,
                opa,
                fill_rule,
                ..
            } => {
                let color = paint_color(paint);
                if tx == Fixed::ZERO && ty == Fixed::ZERO {
                    self.fill_path_inner(path.commands(), clip, &color, *opa, *fill_rule);
                } else {
                    let translate = Transform::translate(tx, ty);
                    self.fill_path_transformed_inner(
                        path, clip, &translate, &color, *opa, *fill_rule,
                    );
                }
            }
            DrawCommand::StrokePath { .. } => unreachable!("stroke path returns before dispatch"),
        }
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        self.device.check()?;
        if let Some(error) = self.failure {
            return Err(error);
        }
        Ok(())
    }

    fn supports_offscreen(&self) -> bool {
        true
    }

    fn offscreen_format(&self) -> Option<crate::render::texture::ColorFormat> {
        Some(crate::render::texture::ColorFormat::RGBA8888)
    }

    fn sample_target_region(
        &self,
        src: &Rect,
    ) -> Result<Option<crate::render::texture::Texture<'static>>, RenderError> {
        let Some(phys) = self.physical_clip_rect(src) else {
            return Ok(None);
        };
        readback::texture(&*self.device.canvas()?, phys, self.target_alpha()).map(Some)
    }

    fn read_target_region(
        &self,
        src: &Rect,
        dst: &mut crate::render::texture::Texture,
    ) -> Result<(), RenderError> {
        let Some(phys) = self.physical_clip_rect(src) else {
            return Ok(());
        };
        let (x, y, _, _) = self.viewport.rect_to_physical_pixel_bounds(*src);
        readback::region_into(
            &*self.device.canvas()?,
            phys,
            (x, y),
            dst,
            self.target_alpha(),
        )
    }

    fn modify_target_region(
        &mut self,
        src: &Rect,
        f: &mut dyn FnMut(&mut crate::render::texture::Texture) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        let Some(phys) = self.physical_clip_rect(src) else {
            return Ok(false);
        };
        let alpha = self.target_alpha();
        let fallback = self
            .projective_fallback
            .as_deref_mut()
            .ok_or(RenderError::MissingWorkspace)?;
        let region = FallbackRegion::rgba8(phys, fallback.requirements())?;
        if region.required_bytes() > fallback.capacity() {
            return Err(RenderError::InsufficientWorkspace {
                required_bytes: region.required_bytes(),
                capacity_bytes: fallback.capacity(),
            });
        }
        let plan =
            ProjectiveFallbackPlan::from_region(region, self.viewport, fallback.requirements())?;
        readback::edit(self.device, region, fallback.target_mut(plan), alpha, f)?;
        Ok(true)
    }
}

fn check_target_workspace<S: AsRef<[u8]> + AsMut<[u8]>>(
    fallback: Option<&ProjectiveFallback<S>>,
    layout: crate::render::PlaneLayout,
) -> Result<(), RenderError> {
    let fallback = fallback.ok_or(RenderError::MissingWorkspace)?;
    let region = FallbackRegion::rgba8(
        PhysicalRect::from_size(layout.width(), layout.height()),
        fallback.requirements(),
    )?;
    if region.required_bytes() > fallback.capacity() {
        return Err(RenderError::InsufficientWorkspace {
            required_bytes: region.required_bytes(),
            capacity_bytes: fallback.capacity(),
        });
    }
    Ok(())
}

#[cfg(feature = "perf")]
fn trace_target_workspace(layout: crate::render::PlaneLayout, error: RenderError) {
    use crate::core::perf::{
        DecisionOutcome, DecisionStorage, ResourceDecision, ResourceKind, decision,
    };
    let (outcome, requested, available) = match error {
        RenderError::MissingWorkspace => (DecisionOutcome::WorkspaceUnavailable, None, 0),
        RenderError::InsufficientWorkspace {
            required_bytes,
            capacity_bytes,
        } => (
            DecisionOutcome::Budget,
            Some(required_bytes),
            capacity_bytes,
        ),
        _ => return,
    };
    decision(ResourceDecision {
        kind: ResourceKind::SdlTargetWorkspace,
        resource: 0,
        resource_known: false,
        requested_bytes: requested.unwrap_or(0) as u64,
        requested_known: requested.is_some(),
        available_bytes: available as u64,
        scale: Fixed::ONE,
        width: layout.width(),
        height: layout.height(),
        outcome,
        storage: DecisionStorage::Native,
        slot: u8::MAX,
        retained: false,
    });
}

#[cfg(feature = "perf")]
fn trace_transfer(
    kind: crate::core::perf::TransferKind,
    width: u16,
    height: u16,
    format: ColorFormat,
    issued: bool,
) {
    let payload = crate::render::PlaneLayout::packed(width, height, format)
        .ok()
        .map(|layout| layout.required_bytes());
    crate::core::perf::transfer(
        kind,
        width,
        height,
        payload,
        if issued {
            crate::core::perf::SubmissionOutcome::Issued
        } else {
            crate::core::perf::SubmissionOutcome::Failed
        },
    );
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> Renderer for SdlGpuRenderer<'_, S> {
    type TargetState = target::TargetState;

    fn plan_target(
        &self,
        layout: crate::render::PlaneLayout,
    ) -> Result<Option<crate::render::TargetPlan>, RenderError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        let plan = target::plan(self.device, layout)?;
        match check_target_workspace(self.projective_fallback.as_deref(), layout) {
            Ok(()) => Ok(plan),
            Err(
                error @ (RenderError::MissingWorkspace | RenderError::InsufficientWorkspace { .. }),
            ) => {
                #[cfg(feature = "perf")]
                trace_target_workspace(layout, error);
                #[cfg(not(feature = "perf"))]
                let _ = error;
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn can_reuse_target(
        &self,
        target: &dyn crate::render::BackendTarget,
        plan: &crate::render::TargetPlan,
    ) -> Result<bool, RenderError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        target::can_reuse(self.device, target, plan)
    }

    fn create_target(
        &mut self,
        plan: &crate::render::TargetPlan,
    ) -> Result<Box<dyn crate::render::BackendTarget>, RenderError> {
        target::create(self.device, plan)
    }

    fn bind_target(
        &mut self,
        target: &mut dyn crate::render::BackendTarget,
        viewport: Viewport,
        update: crate::render::TargetUpdate,
        _workspace: &mut [u8],
    ) -> Result<Self::TargetState, RenderError> {
        check_target_workspace(
            self.projective_fallback.as_deref(),
            target.descriptor().layout,
        )?;
        let state = target::bind(
            self.device,
            target,
            update,
            viewport,
            self.viewport,
            self.failure,
            self.native_target,
        )?;
        self.viewport = viewport;
        self.failure = None;
        self.native_target = true;
        Ok(state)
    }

    fn restore_target(
        &mut self,
        state: Self::TargetState,
        completed: bool,
    ) -> Result<(), RenderError> {
        self.viewport = state.viewport;
        self.failure = state.failure;
        self.native_target = state.native;
        target::restore(self.device, state, completed)
    }

    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        SdlGpuRenderer::route(self, request)
    }

    fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        let request = &draw.request();
        if draw.output_scale() != self.viewport.scale() {
            return Err(RenderError::InvalidScope);
        }
        let region = draw.texture_region().map(|source| source.region());
        if region.is_some_and(|area| area.is_empty()) {
            return Ok(());
        }
        let result =
            SdlGpuRenderer::submit_routed(self, request, draw.route(), draw.texture_region());
        if let Err(error) = result {
            self.failure.get_or_insert(error);
        }
        result
    }

    fn prepare<'data>(
        &mut self,
        request: DrawRequest<'_, 'data>,
        route: RenderRoute,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Result<crate::render::PreparedDraw<'data>, RenderError>> {
        let result = (|| {
            if let DrawCommand::Blit {
                texture, composite, ..
            } = request.command
                && route == RenderRoute::Native
                && self.texture_cache.can_sample(texture, *composite)?
            {
                return core::task::Poll::Ready(crate::render::PreparedDraw::native(
                    request,
                    route,
                    self.viewport.scale(),
                ));
            }
            if route == RenderRoute::Native {
                crate::render::PreparedDraw::poll_upload(request, route, self.viewport.scale(), cx)
            } else {
                crate::render::PreparedDraw::poll_complete(
                    request,
                    route,
                    self.viewport.scale(),
                    cx,
                )
            }
        })();
        if let core::task::Poll::Ready(Err(error)) = result {
            self.failure.get_or_insert(error);
        }
        result
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        SdlGpuRenderer::flush(self)
    }

    fn output_scale(&self) -> Fixed {
        SdlGpuRenderer::output_scale(self)
    }

    fn plan_scope(&self, bounds: &Rect) -> Result<FallbackRegion, RenderError> {
        FallbackRegion::from_logical_bounds(
            *bounds,
            self.viewport,
            self.projective_fallback
                .as_ref()
                .map(|fallback| fallback.capacity()),
        )
    }

    fn supports_offscreen(&self) -> bool {
        SdlGpuRenderer::supports_offscreen(self)
    }

    fn offscreen_format(&self) -> Option<ColorFormat> {
        SdlGpuRenderer::offscreen_format(self)
    }

    fn sample_target_region(&self, src: &Rect) -> Result<Option<Texture<'static>>, RenderError> {
        SdlGpuRenderer::sample_target_region(self, src)
    }

    fn read_target_region(&self, src: &Rect, dst: &mut Texture) -> Result<(), RenderError> {
        SdlGpuRenderer::read_target_region(self, src, dst)
    }

    fn modify_target_region(
        &mut self,
        src: &Rect,
        f: &mut dyn FnMut(&mut Texture) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        let result = SdlGpuRenderer::modify_target_region(self, src, f);
        if let Err(error) = result {
            self.failure.get_or_insert(error);
        }
        result
    }
}

#[inline]
fn offset_rect(r: &Rect, tx: Fixed, ty: Fixed) -> Rect {
    if tx == Fixed::ZERO && ty == Fixed::ZERO {
        return *r;
    }
    Rect {
        x: r.x + tx,
        y: r.y + ty,
        w: r.w,
        h: r.h,
    }
}

#[inline]
fn offset_point(p: &crate::types::Point, tx: Fixed, ty: Fixed) -> crate::types::Point {
    crate::types::Point {
        x: p.x + tx,
        y: p.y + ty,
    }
}

/// Intersect `area` with `clip` and convert to an integer-pixel
/// `sdl2::rect::Rect`. Both inputs are assumed to be in physical pixels
/// (render_system runs `scale_rects` before calling into the renderer).
/// Returns `None` if the intersection is empty.
pub(super) fn sdl_pixel_rect(area: &Rect, clip: &Rect) -> Option<sdl2::rect::Rect> {
    let inter = area.intersect(clip)?;
    let (x0, y0, x1, y1) = inter.pixel_bounds();
    let (Ok(width), Ok(height)) = (u32::try_from(x1 - x0), u32::try_from(y1 - y0)) else {
        return None;
    };
    if width == 0 || height == 0 {
        return None;
    }
    Some(sdl2::rect::Rect::new(x0, y0, width, height))
}

/// Configure the canvas draw colour + blend mode for a solid primitive
/// using `(color, opa)`. Blend off when fully opaque to skip the blend
/// shader path.
pub(super) fn apply_solid_color(canvas: &mut SdlCanvas<Window>, color: &Color, opa: u8) {
    let a = ((color.a as u16) * (opa as u16) / 255) as u8;
    canvas.set_blend_mode(if a == 255 {
        sdl2::render::BlendMode::NONE
    } else {
        sdl2::render::BlendMode::BLEND
    });
    canvas.set_draw_color(sdl2::pixels::Color::RGBA(color.r, color.g, color.b, a));
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> Canvas for SdlGpuRenderer<'_, S> {
    fn fill_rect(&mut self, area: &Rect, clip: &Rect, color: &Color, radius: Fixed, opa: u8) {
        self.fill_rect_inner(area, clip, color, radius, opa);
    }

    fn stroke_rect(
        &mut self,
        area: &Rect,
        clip: &Rect,
        width: Fixed,
        color: &Color,
        radius: Fixed,
        opa: u8,
    ) {
        self.stroke_rect_inner(area, clip, width, color, radius, opa);
    }

    fn draw_line(
        &mut self,
        p1: Point,
        p2: Point,
        clip: &Rect,
        width: Fixed,
        color: &Color,
        opa: u8,
    ) {
        self.draw_line_inner(p1, p2, clip, width, color, opa);
    }

    fn fill_path(
        &mut self,
        path: &Path,
        clip: &Rect,
        paint: &Paint,
        opa: u8,
        fill_rule: crate::render::raster::FillRule,
    ) {
        if !matches!(paint, Paint::Color(_)) {
            let command = DrawCommand::FillPath {
                path,
                transform: Transform::IDENTITY,
                paint,
                opa,
                fill_rule,
            };
            let request = DrawRequest::new(&command, *clip);
            if let Err(error) = self
                .route(&request)
                .and_then(|route| self.submit_routed(&request, route, None))
            {
                self.failure.get_or_insert(error);
            }
            return;
        }
        let color = paint_color(paint);
        self.fill_path_inner(path.commands(), clip, &color, opa, fill_rule);
    }

    fn stroke_path(
        &mut self,
        path: &Path,
        clip: &Rect,
        width: Fixed,
        paint: &Paint,
        opa: u8,
        cap: crate::render::raster::LineCap,
        join: crate::render::raster::LineJoin,
        miter_limit: Fixed,
        dash: &[Fixed],
    ) {
        if !matches!(paint, Paint::Color(_)) {
            let command = DrawCommand::StrokePath {
                path,
                transform: Transform::IDENTITY,
                paint,
                width,
                opa,
                line_cap: cap,
                line_join: join,
                miter_limit,
                dash,
            };
            let request = DrawRequest::new(&command, *clip);
            if let Err(error) = self
                .route(&request)
                .and_then(|route| self.submit_routed(&request, route, None))
            {
                self.failure.get_or_insert(error);
            }
            return;
        }
        let color = paint_color(paint);
        self.stroke_path_styled_inner(
            path.commands(),
            clip,
            &Transform::IDENTITY,
            StrokeSpec {
                width,
                cap,
                join,
                miter_limit,
                dash,
                dash_scale: Fixed::ONE,
            },
            &color,
            opa,
        );
    }

    fn blit(
        &mut self,
        src: &Texture,
        src_rect: &Rect,
        dst: Point,
        dst_size: Point,
        clip: &Rect,
        opa: u8,
        radius: Fixed,
        composite: CompositeMode,
    ) {
        if radius != Fixed::ZERO {
            unimplemented!("sdl_gpu backend: Blit.radius mask not implemented; use SwRenderer");
        }
        self.blit_inner(src, src_rect, dst, dst_size, clip, opa, composite, None);
    }

    fn clear(&mut self, area: &PhysicalRect, color: &Color) {
        if self.failure.is_some() {
            return;
        }
        let (width, height) = self.viewport.physical_size();
        let Some(area) = area.intersection(PhysicalRect::from_size(width, height)) else {
            return;
        };
        let result = self.device.canvas().and_then(|canvas| {
            target_state::clear_region(&*canvas, area, *color, self.target_alpha())
        });
        if let Err(error) = result {
            self.device.poison();
            self.failure.get_or_insert(error);
        }
    }

    fn draw_glyph_run(
        &mut self,
        pos: &Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        font: &crate::render::font::Font,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        self.draw_glyph_run_inner(label::GlyphRunDraw {
            pos,
            glyphs,
            font,
            transform: &Transform::IDENTITY,
            clip,
            color,
            opacity: opa,
        });
    }

    fn draw_posed_glyph_run(
        &mut self,
        pos: &Point,
        glyphs: crate::render::PosedGlyphs<'_>,
        font: &crate::render::font::Font,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        self.draw_posed_glyph_run_inner(label::PosedGlyphRunDraw {
            pos,
            glyphs: glyphs.glyphs(),
            frames: glyphs.frames(),
            font,
            transform: &Transform::IDENTITY,
            clip,
            color,
            opacity: opa,
        });
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        SdlGpuRenderer::flush(self)
    }
}
