//! Dual-backend browser surface & renderer for `mirui-mirvm-playground`.
//!
//! Switches live between native HTML5 `WebCanvasRenderer` and real embedded
//! `mirui` `SwRenderer` rendering directly into a genuine `ColorFormat` byte
//! framebuffer (`RGB565`, `RGB565Swapped`, `RGB888`, `RGBA8888`, `BGRA8888`)
//! without restarting the VM or losing live `Model` state.

#![cfg(target_arch = "wasm32")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::task::{Context, Poll};

use mirui::render::canvas::{Canvas, Paint};
use mirui::render::command::CompositeMode;
use mirui::render::factory::{
    ActiveFlush, FramePaintContext, FullFrameFactory, PresentError, PresentTimings,
    RendererFactory, SwRendererFactory, present_full_frame, snapshot_full_frame,
};
use mirui::render::font::Font;
use mirui::render::path::Path;
use mirui::render::raster::{FillRule, LineCap, LineJoin};
use mirui::render::renderer::{
    DrawRequest, FallbackRegion, RenderError, RenderRoute, Renderer, TextRunIdentity,
};
use mirui::render::sw::{SwQuality, SwRasterizer, SwRenderer};
use mirui::render::target::{BackendTarget, TargetPlan, TargetUpdate};
use mirui::render::texture::{ColorFormat, Texture};
use mirui::render::web_canvas::{WebCanvasRenderer, WebCanvasRendererFactory};
use mirui::render::{PlaneLayout, PosedGlyphs, PreparedDraw, ProjectiveFallback};
use mirui::surface::web_canvas::{WebCanvasError, WebCanvasSurface};
use mirui::surface::{
    BackbufferPersistence, DisplayInfo, FramebufferAccess, HostCapabilities, InputEvent,
    PresentFilter, SafeAreaInsets, Surface, SurfaceSizeControl, WindowModeControl,
};
use mirui::types::{Color, Fixed, PhysicalRect, Point, Rect, Transform, Viewport};
use mirui::ui::clipboard::{ClipboardDispatch, ClipboardRead, ClipboardWrite};
use mirui::ui::text_input::TextInputState;
use wasm_bindgen::Clamped;
use web_sys::{HtmlCanvasElement, ImageData};

use crate::preflight::Drawing;

const PROJECTIVE_FALLBACK_BYTES: usize = 8 * 1024 * 1024;
const SW_SDF_CACHE_BYTES: usize = 96 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RenderBackendMode {
    #[default]
    WebCanvas,
    Software(ColorFormat),
}

impl RenderBackendMode {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "web" | "canvas" | "canvas2d" => Some(Self::WebCanvas),
            "sw:rgba8888" | "rgba8888" => Some(Self::Software(ColorFormat::RGBA8888)),
            "sw:bgra8888" | "bgra8888" => Some(Self::Software(ColorFormat::BGRA8888)),
            "sw:rgb888" | "rgb888" => Some(Self::Software(ColorFormat::RGB888)),
            "sw:rgb565" | "rgb565" => Some(Self::Software(ColorFormat::RGB565)),
            "sw:rgb565_swapped" | "sw:rgb565be" | "rgb565_swapped" | "rgb565be" => {
                Some(Self::Software(ColorFormat::RGB565Swapped))
            }
            _ => None,
        }
    }

    pub(crate) fn color_format(self) -> ColorFormat {
        match self {
            Self::WebCanvas => ColorFormat::RGBA8888,
            Self::Software(fmt) => fmt,
        }
    }
}

/// Browser `<canvas>` surface that can serve either native Canvas 2D draws or
/// genuine CPU framebuffer draws in any `mirui` [`ColorFormat`].
pub(crate) struct PlaygroundSurface {
    inner: WebCanvasSurface,
    mode: Cell<RenderBackendMode>,
    dirty_config: Cell<bool>,
    fb: Vec<u8>,
    fb_size: (u16, u16),
    fb_format: ColorFormat,
    rgba_scratch: Vec<u8>,
}

impl PlaygroundSurface {
    pub(crate) fn new(canvas: HtmlCanvasElement) -> Result<Self, WebCanvasError> {
        let inner = WebCanvasSurface::new(canvas)?;
        Ok(Self {
            inner,
            mode: Cell::new(RenderBackendMode::WebCanvas),
            dirty_config: Cell::new(false),
            fb: Vec::new(),
            fb_size: (0, 0),
            fb_format: ColorFormat::RGBA8888,
            rgba_scratch: Vec::new(),
        })
    }

    pub(crate) fn mode(&self) -> RenderBackendMode {
        self.mode.get()
    }

    pub(crate) fn set_mode(&self, next: RenderBackendMode) {
        if self.mode.get() != next {
            self.mode.set(next);
            self.dirty_config.set(true);
            let filter = match next {
                RenderBackendMode::WebCanvas => PresentFilter::Linear,
                RenderBackendMode::Software(_) => PresentFilter::Nearest,
            };
            self.inner.set_present_filter(filter);
        }
    }

    pub(crate) fn set_safe_area_override(&self, insets: Option<SafeAreaInsets>) {
        self.inner.set_safe_area_override(insets);
        self.dirty_config.set(true);
    }

    pub(crate) fn set_scale_override(&self, scale: Option<Fixed>) {
        self.inner.set_scale_override(scale);
        self.dirty_config.set(true);
    }

    fn ensure_fb(&mut self, fmt: ColorFormat) -> Result<(u16, u16), RenderError> {
        let (pw32, ph32) = self.inner.physical_size();
        let pw = u16::try_from(pw32.max(1)).map_err(|_| RenderError::InvalidGeometry)?;
        let ph = u16::try_from(ph32.max(1)).map_err(|_| RenderError::InvalidGeometry)?;
        let bpp = fmt.bytes_per_pixel();
        let needed = usize::from(pw)
            .checked_mul(usize::from(ph))
            .and_then(|px| px.checked_mul(bpp))
            .ok_or(RenderError::InvalidGeometry)?;
        if self.fb_size != (pw, ph) || self.fb_format != fmt || self.fb.len() != needed {
            self.fb.clear();
            self.fb.resize(needed, 0);
            self.fb_size = (pw, ph);
            self.fb_format = fmt;
        }
        Ok((pw, ph))
    }

    fn flush_sw_region(&mut self, area: PhysicalRect, fmt: ColorFormat) -> Result<(), RenderError> {
        let (fb_w, fb_h) = self.fb_size;
        if fb_w == 0 || fb_h == 0 || area.is_empty() {
            return Ok(());
        }
        let Some(bounds) = PhysicalRect::new(0, 0, fb_w, fb_h) else {
            return Ok(());
        };
        let Some(clipped) = area.intersection(bounds) else {
            return Ok(());
        };
        let ax = usize::from(clipped.x());
        let ay = usize::from(clipped.y());
        let aw = usize::from(clipped.width());
        let ah = usize::from(clipped.height());
        let needed = aw
            .checked_mul(ah)
            .and_then(|px| px.checked_mul(4))
            .ok_or(RenderError::InvalidGeometry)?;
        if self.rgba_scratch.len() < needed {
            self.rgba_scratch.resize(needed, 0);
        }

        let fb_w_usize = usize::from(fb_w);
        let bpp = fmt.bytes_per_pixel();
        let src_stride = fb_w_usize * bpp;
        let dst = &mut self.rgba_scratch[..needed];
        let src = &self.fb;

        match fmt {
            ColorFormat::RGBA8888 => {
                let row_bytes = aw * 4;
                for row in 0..ah {
                    let s0 = (ay + row) * src_stride + ax * 4;
                    let d0 = row * row_bytes;
                    dst[d0..d0 + row_bytes].copy_from_slice(&src[s0..s0 + row_bytes]);
                }
            }
            ColorFormat::BGRA8888 => {
                for row in 0..ah {
                    let s_row = (ay + row) * src_stride + ax * 4;
                    let d_row = row * aw * 4;
                    for col in 0..aw {
                        let s = s_row + col * 4;
                        let d = d_row + col * 4;
                        dst[d] = src[s + 2];
                        dst[d + 1] = src[s + 1];
                        dst[d + 2] = src[s];
                        dst[d + 3] = src[s + 3];
                    }
                }
            }
            ColorFormat::RGB888 => {
                for row in 0..ah {
                    let s_row = (ay + row) * src_stride + ax * 3;
                    let d_row = row * aw * 4;
                    for col in 0..aw {
                        let s = s_row + col * 3;
                        let d = d_row + col * 4;
                        dst[d] = src[s];
                        dst[d + 1] = src[s + 1];
                        dst[d + 2] = src[s + 2];
                        dst[d + 3] = 255;
                    }
                }
            }
            ColorFormat::RGB565 => {
                for row in 0..ah {
                    let s_row = (ay + row) * src_stride + ax * 2;
                    let d_row = row * aw * 4;
                    for col in 0..aw {
                        let s = s_row + col * 2;
                        let px = u16::from_le_bytes([src[s], src[s + 1]]);
                        let r5 = ((px >> 11) & 0x1F) as u8;
                        let g6 = ((px >> 5) & 0x3F) as u8;
                        let b5 = (px & 0x1F) as u8;
                        let d = d_row + col * 4;
                        dst[d] = (r5 << 3) | (r5 >> 2);
                        dst[d + 1] = (g6 << 2) | (g6 >> 4);
                        dst[d + 2] = (b5 << 3) | (b5 >> 2);
                        dst[d + 3] = 255;
                    }
                }
            }
            ColorFormat::RGB565Swapped => {
                for row in 0..ah {
                    let s_row = (ay + row) * src_stride + ax * 2;
                    let d_row = row * aw * 4;
                    for col in 0..aw {
                        let s = s_row + col * 2;
                        let px = u16::from_be_bytes([src[s], src[s + 1]]);
                        let r5 = ((px >> 11) & 0x1F) as u8;
                        let g6 = ((px >> 5) & 0x3F) as u8;
                        let b5 = (px & 0x1F) as u8;
                        let d = d_row + col * 4;
                        dst[d] = (r5 << 3) | (r5 >> 2);
                        dst[d + 1] = (g6 << 2) | (g6 >> 4);
                        dst[d + 2] = (b5 << 3) | (b5 >> 2);
                        dst[d + 3] = 255;
                    }
                }
            }
        }

        let image = ImageData::new_with_u8_clamped_array_and_sh(
            Clamped(&self.rgba_scratch[..needed]),
            aw as u32,
            ah as u32,
        )
        .map_err(|_| RenderError::BackendFailure)?;
        self.inner
            .ctx()
            .put_image_data(&image, ax as f64, ay as f64)
            .map_err(|_| RenderError::BackendFailure)?;
        Ok(())
    }
}

impl FramebufferAccess for PlaygroundSurface {
    fn framebuffer(&mut self) -> Texture<'_> {
        self.try_framebuffer()
            .expect("playground software framebuffer allocation failed")
    }

    fn try_framebuffer(&mut self) -> Result<Texture<'_>, RenderError> {
        let fmt = self.mode.get().color_format();
        let (pw, ph) = self.ensure_fb(fmt)?;
        Texture::new(&mut self.fb, pw, ph, fmt)
    }
}

impl Surface for PlaygroundSurface {
    fn size_control(&mut self) -> Option<SurfaceSizeControl> {
        self.inner.size_control()
    }

    fn window_mode_control(&mut self) -> Option<WindowModeControl> {
        self.inner.window_mode_control()
    }

    fn service_user_gesture(&mut self) {
        self.inner.service_user_gesture();
    }

    fn display_info(&self) -> DisplayInfo {
        let mut info = self.inner.display_info();
        info.format = self.mode.get().color_format();
        info
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        self.inner.safe_area_insets()
    }

    fn host_capabilities(&self) -> HostCapabilities {
        self.inner.host_capabilities()
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        match self.mode.get() {
            RenderBackendMode::WebCanvas => self.inner.flush(area),
            RenderBackendMode::Software(fmt) => self.flush_sw_region(area, fmt),
        }
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.inner.poll_event()
    }

    fn frame_end(&mut self) -> Result<(), RenderError> {
        self.inner.frame_end()
    }

    fn set_text_input(&mut self, state: Option<TextInputState>) {
        self.inner.set_text_input(state);
    }

    fn write_clipboard(&mut self, request: ClipboardWrite) -> ClipboardDispatch {
        self.inner.write_clipboard(request)
    }

    fn read_clipboard(&mut self, request: ClipboardRead) -> ClipboardDispatch {
        self.inner.read_clipboard(request)
    }

    fn persistence(&self) -> BackbufferPersistence {
        BackbufferPersistence::Persistent
    }

    fn needs_redraw(&self) -> bool {
        self.inner.needs_redraw() || self.dirty_config.get()
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        self.dirty_config.set(false);
        self.inner.end_flush()
    }

    fn physical_size(&self) -> (u32, u32) {
        self.inner.physical_size()
    }
}

pub(crate) struct PlaygroundRendererFactory {
    web: WebCanvasRendererFactory,
    sw: SwRendererFactory,
    drawing: Rc<RefCell<Drawing>>,
}

impl PlaygroundRendererFactory {
    pub(crate) fn new(drawing: Rc<RefCell<Drawing>>) -> Self {
        let capture = Rc::clone(&drawing);
        let web = WebCanvasRendererFactory::new()
            .draw_observer(move |draw| capture.borrow_mut().observe(draw.geometry_feature()))
            .projective_fallback(ProjectiveFallback::new(vec![0; PROJECTIVE_FALLBACK_BYTES]));
        let sw = SwRendererFactory::projective()
            .with_quality(SwQuality::STANDARD)
            .with_sdf_cache_bytes(SW_SDF_CACHE_BYTES);
        Self { web, sw, drawing }
    }
}

pub(crate) enum PlaygroundTargetState<'a> {
    Web(<WebCanvasRenderer<'a> as Renderer>::TargetState),
    Sw(<SwRenderer<'a> as Renderer>::TargetState),
}

pub(crate) enum PlaygroundRenderer<'a> {
    Web(WebCanvasRenderer<'a>),
    Sw {
        inner: SwRenderer<'a>,
        drawing: Rc<RefCell<Drawing>>,
    },
}

impl FullFrameFactory<PlaygroundSurface> for PlaygroundRendererFactory {
    type Renderer<'a>
        = PlaygroundRenderer<'a>
    where
        Self: 'a;

    fn make<'a>(
        &'a mut self,
        backend: &'a mut PlaygroundSurface,
        transform: &Viewport,
    ) -> PlaygroundRenderer<'a> {
        match backend.mode() {
            RenderBackendMode::WebCanvas => {
                PlaygroundRenderer::Web(self.web.make(&mut backend.inner, transform))
            }
            RenderBackendMode::Software(_) => PlaygroundRenderer::Sw {
                inner: self.sw.make(backend, transform),
                drawing: Rc::clone(&self.drawing),
            },
        }
    }

    fn try_make<'a>(
        &'a mut self,
        backend: &'a mut PlaygroundSurface,
        transform: &Viewport,
    ) -> Result<PlaygroundRenderer<'a>, RenderError> {
        match backend.mode() {
            RenderBackendMode::WebCanvas => Ok(PlaygroundRenderer::Web(
                self.web.make(&mut backend.inner, transform),
            )),
            RenderBackendMode::Software(_) => Ok(PlaygroundRenderer::Sw {
                inner: self.sw.try_make(backend, transform)?,
                drawing: Rc::clone(&self.drawing),
            }),
        }
    }
}

impl RendererFactory<PlaygroundSurface> for PlaygroundRendererFactory {
    fn supports_projective(&self) -> Option<bool> {
        Some(true)
    }

    fn supports_scroll_blit(&self) -> bool {
        false
    }

    fn present_frame(
        &mut self,
        flush: ActiveFlush<'_, PlaygroundSurface>,
        viewport: &Viewport,
        plan: &mirui::ui::dirty::DirtyRegions,
        physical: &[PhysicalRect],
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
    ) -> Result<PresentTimings, PresentError> {
        present_full_frame(self, flush, viewport, plan, physical, clock_ns, paint)
    }

    fn snapshot_frame<R>(
        &mut self,
        flush: ActiveFlush<'_, PlaygroundSurface>,
        viewport: &Viewport,
        plan: &mirui::ui::dirty::DirtyRegions,
        area: PhysicalRect,
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
        readback: impl FnOnce(&mut dyn Renderer, &Viewport) -> Result<R, RenderError>,
    ) -> Result<(PresentTimings, Result<R, RenderError>), PresentError> {
        snapshot_full_frame(self, flush, viewport, plan, area, clock_ns, paint, readback)
    }

    fn prepare_text_raster_scratch(
        &mut self,
        viewport: &Viewport,
        max_logical_width: u16,
        max_logical_height: u16,
        retained_runs: usize,
    ) -> Result<(), RenderError> {
        self.web.prepare_text_raster_scratch(
            viewport,
            max_logical_width,
            max_logical_height,
            retained_runs,
        )
    }

    fn trim_memory(&mut self) {
        self.web.trim_memory();
        <SwRendererFactory as RendererFactory<PlaygroundSurface>>::trim_memory(&mut self.sw);
    }
}

impl Canvas for PlaygroundRenderer<'_> {
    fn fill_path(&mut self, path: &Path, clip: &Rect, paint: &Paint, opa: u8, fill_rule: FillRule) {
        match self {
            Self::Web(r) => r.fill_path(path, clip, paint, opa, fill_rule),
            Self::Sw { inner, .. } => inner.fill_path(path, clip, paint, opa, fill_rule),
        }
    }

    fn stroke_path(
        &mut self,
        path: &Path,
        clip: &Rect,
        width: Fixed,
        paint: &Paint,
        opa: u8,
        cap: LineCap,
        join: LineJoin,
        miter_limit: Fixed,
        dash: &[Fixed],
    ) {
        match self {
            Self::Web(r) => {
                r.stroke_path(path, clip, width, paint, opa, cap, join, miter_limit, dash)
            }
            Self::Sw { inner, .. } => {
                inner.stroke_path(path, clip, width, paint, opa, cap, join, miter_limit, dash)
            }
        }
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
        match self {
            Self::Web(r) => r.blit(src, src_rect, dst, dst_size, clip, opa, radius, composite),
            Self::Sw { inner, .. } => {
                inner.blit(src, src_rect, dst, dst_size, clip, opa, radius, composite)
            }
        }
    }

    fn clear(&mut self, area: &PhysicalRect, color: &Color) {
        match self {
            Self::Web(r) => r.clear(area, color),
            Self::Sw { inner, .. } => inner.clear(area, color),
        }
    }

    fn draw_glyph_run(
        &mut self,
        pos: &Point,
        glyphs: &[mirui::text::PositionedGlyph],
        font: &Font,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        match self {
            Self::Web(r) => r.draw_glyph_run(pos, glyphs, font, clip, color, opa),
            Self::Sw { inner, .. } => inner.draw_glyph_run(pos, glyphs, font, clip, color, opa),
        }
    }

    fn draw_posed_glyph_run(
        &mut self,
        pos: &Point,
        glyphs: PosedGlyphs<'_>,
        font: &Font,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        match self {
            Self::Web(r) => r.draw_posed_glyph_run(pos, glyphs, font, clip, color, opa),
            Self::Sw { inner, .. } => {
                inner.draw_posed_glyph_run(pos, glyphs, font, clip, color, opa)
            }
        }
    }

    fn flush(&mut self) -> Result<(), RenderError> {
        match self {
            Self::Web(r) => Canvas::flush(r),
            Self::Sw { inner, .. } => Canvas::flush(inner),
        }
    }

    fn push_clip(&mut self, path: &Path, transform: &Transform, fill_rule: FillRule) {
        match self {
            Self::Web(r) => r.push_clip(path, transform, fill_rule),
            Self::Sw { inner, .. } => inner.push_clip(path, transform, fill_rule),
        }
    }

    fn pop_clip(&mut self) {
        match self {
            Self::Web(r) => r.pop_clip(),
            Self::Sw { inner, .. } => inner.pop_clip(),
        }
    }

    fn fill_rect(&mut self, area: &Rect, clip: &Rect, color: &Color, radius: Fixed, opa: u8) {
        match self {
            Self::Web(r) => r.fill_rect(area, clip, color, radius, opa),
            Self::Sw { inner, .. } => inner.fill_rect(area, clip, color, radius, opa),
        }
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
        match self {
            Self::Web(r) => r.stroke_rect(area, clip, width, color, radius, opa),
            Self::Sw { inner, .. } => inner.stroke_rect(area, clip, width, color, radius, opa),
        }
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
        match self {
            Self::Web(r) => r.draw_line(p1, p2, clip, width, color, opa),
            Self::Sw { inner, .. } => inner.draw_line(p1, p2, clip, width, color, opa),
        }
    }

    fn draw_arc(
        &mut self,
        center: Point,
        radius: Fixed,
        start_angle: Fixed,
        end_angle: Fixed,
        clip: &Rect,
        width: Fixed,
        color: &Color,
        opa: u8,
    ) {
        match self {
            Self::Web(r) => r.draw_arc(
                center,
                radius,
                start_angle,
                end_angle,
                clip,
                width,
                color,
                opa,
            ),
            Self::Sw { inner, .. } => inner.draw_arc(
                center,
                radius,
                start_angle,
                end_angle,
                clip,
                width,
                color,
                opa,
            ),
        }
    }
}

impl<'a> Renderer for PlaygroundRenderer<'a> {
    type TargetState = PlaygroundTargetState<'a>;

    fn software_rasterizer(&self) -> SwRasterizer {
        match self {
            Self::Web(r) => r.software_rasterizer(),
            Self::Sw { inner, .. } => inner.software_rasterizer(),
        }
    }

    fn plan_target(&self, layout: PlaneLayout) -> Result<Option<TargetPlan>, RenderError> {
        match self {
            Self::Web(r) => r.plan_target(layout),
            Self::Sw { inner, .. } => inner.plan_target(layout),
        }
    }

    fn can_reuse_target(
        &self,
        target: &dyn BackendTarget,
        plan: &TargetPlan,
    ) -> Result<bool, RenderError> {
        match self {
            Self::Web(r) => r.can_reuse_target(target, plan),
            Self::Sw { inner, .. } => inner.can_reuse_target(target, plan),
        }
    }

    fn create_target(&mut self, plan: &TargetPlan) -> Result<Box<dyn BackendTarget>, RenderError> {
        match self {
            Self::Web(r) => r.create_target(plan),
            Self::Sw { inner, .. } => inner.create_target(plan),
        }
    }

    fn bind_target(
        &mut self,
        target: &mut dyn BackendTarget,
        viewport: Viewport,
        update: TargetUpdate,
        workspace: &mut [u8],
    ) -> Result<Self::TargetState, RenderError> {
        match self {
            Self::Web(r) => Ok(PlaygroundTargetState::Web(
                r.bind_target(target, viewport, update, workspace)?,
            )),
            Self::Sw { inner, .. } => Ok(PlaygroundTargetState::Sw(
                inner.bind_target(target, viewport, update, workspace)?,
            )),
        }
    }

    fn restore_target(
        &mut self,
        state: Self::TargetState,
        completed: bool,
    ) -> Result<(), RenderError> {
        match (self, state) {
            (Self::Web(r), PlaygroundTargetState::Web(st)) => r.restore_target(st, completed),
            (Self::Sw { inner, .. }, PlaygroundTargetState::Sw(st)) => {
                inner.restore_target(st, completed)
            }
            _ => Err(RenderError::InvalidScope),
        }
    }

    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        match self {
            Self::Web(r) => r.route(request),
            Self::Sw { inner, .. } => inner.route(request),
        }
    }

    fn prepare<'data>(
        &mut self,
        request: DrawRequest<'_, 'data>,
        route: RenderRoute,
        cx: &mut Context<'_>,
    ) -> Poll<Result<PreparedDraw<'data>, RenderError>> {
        match self {
            Self::Web(r) => r.prepare(request, route, cx),
            Self::Sw { inner, .. } => inner.prepare(request, route, cx),
        }
    }

    fn submit(&mut self, draw: &PreparedDraw<'_>) -> Result<(), RenderError> {
        match self {
            Self::Web(r) => r.submit(draw),
            Self::Sw { inner, drawing } => {
                drawing
                    .borrow_mut()
                    .observe(draw.request().geometry_feature());
                inner.submit(draw)
            }
        }
    }

    fn submit_text_run(
        &mut self,
        draw: &PreparedDraw<'_>,
        identity: TextRunIdentity,
    ) -> Result<(), RenderError> {
        match self {
            Self::Web(r) => r.submit_text_run(draw, identity),
            Self::Sw { inner, drawing } => {
                drawing
                    .borrow_mut()
                    .observe(draw.request().geometry_feature());
                inner.submit_text_run(draw, identity)
            }
        }
    }

    fn flush(&mut self) -> Result<(), RenderError> {
        match self {
            Self::Web(r) => Renderer::flush(r),
            Self::Sw { inner, .. } => Renderer::flush(inner),
        }
    }

    fn output_scale(&self) -> Fixed {
        match self {
            Self::Web(r) => r.output_scale(),
            Self::Sw { inner, .. } => inner.output_scale(),
        }
    }

    fn supports_offscreen(&self) -> bool {
        match self {
            Self::Web(r) => r.supports_offscreen(),
            Self::Sw { inner, .. } => inner.supports_offscreen(),
        }
    }

    fn offscreen_format(&self) -> Option<ColorFormat> {
        match self {
            Self::Web(r) => r.offscreen_format(),
            Self::Sw { inner, .. } => inner.offscreen_format(),
        }
    }

    fn preferred_target_format(&self) -> Option<ColorFormat> {
        match self {
            Self::Web(r) => r.preferred_target_format(),
            Self::Sw { inner, .. } => inner.preferred_target_format(),
        }
    }

    fn read_target_region(&self, src: &Rect, dst: &mut Texture) -> Result<(), RenderError> {
        match self {
            Self::Web(r) => r.read_target_region(src, dst),
            Self::Sw { inner, .. } => inner.read_target_region(src, dst),
        }
    }

    fn sample_target_region(&self, src: &Rect) -> Result<Option<Texture<'static>>, RenderError> {
        match self {
            Self::Web(r) => r.sample_target_region(src),
            Self::Sw { inner, .. } => inner.sample_target_region(src),
        }
    }

    fn recycle_sampled_target(&mut self, texture: Texture<'static>) {
        match self {
            Self::Web(r) => r.recycle_sampled_target(texture),
            Self::Sw { inner, .. } => inner.recycle_sampled_target(texture),
        }
    }

    fn modify_target_region(
        &mut self,
        src: &Rect,
        f: &mut dyn FnMut(&mut Texture) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        match self {
            Self::Web(r) => r.modify_target_region(src, f),
            Self::Sw { inner, .. } => inner.modify_target_region(src, f),
        }
    }

    fn plan_scope(&self, bounds: &Rect) -> Result<FallbackRegion, RenderError> {
        match self {
            Self::Web(r) => r.plan_scope(bounds),
            Self::Sw { inner, .. } => inner.plan_scope(bounds),
        }
    }

    fn render_scope(
        &mut self,
        region: FallbackRegion,
        draw: &mut dyn FnMut(&mut dyn Renderer) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        match self {
            Self::Web(r) => r.render_scope(region, draw),
            Self::Sw { inner, .. } => inner.render_scope(region, draw),
        }
    }

    fn blur_target_region(&mut self, alpha: Fixed, region: &Rect) -> Result<(), RenderError> {
        match self {
            Self::Web(r) => r.blur_target_region(alpha, region),
            Self::Sw { inner, .. } => inner.blur_target_region(alpha, region),
        }
    }

    fn prepare_readback(&mut self, src: &Rect) -> Result<(), RenderError> {
        match self {
            Self::Web(r) => r.prepare_readback(src),
            Self::Sw { inner, .. } => inner.prepare_readback(src),
        }
    }
}
