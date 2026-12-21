//! Verify a composed renderer with one target and one routed engine.

use std::cell::Cell;

#[cfg(not(feature = "sync"))]
pub use mirui_test_support::sync_cells::local as source_cells;
#[cfg(feature = "sync")]
pub use mirui_test_support::sync_cells::sync as source_cells;

use mirui::render::canvas::{Canvas, Paint};
use mirui::render::command::CompositeMode;
use mirui::render::engine::RenderEngine;
use mirui::render::path::Path;
use mirui::render::renderer::{DrawRequest, RenderError, RenderFeature, RenderRoute, Renderer};
use mirui::render::texture::{ColorFormat, Texture};
use mirui::types::{Color, Fixed, Point, Rect, Transform};
use mirui_macros::compose_backend;

#[path = "../compose_backend_basic/native_targets.rs"]
mod native_targets;

#[path = "../compose_backend_basic/prepared.rs"]
mod prepared;

#[path = "../compose_backend_basic/dispatch.rs"]
mod dispatch;

use mirui_test_support::alloc_track as tracking_allocator;

#[derive(Default)]
struct Counts {
    fill_path: Cell<u32>,
    fill_rule: Cell<Option<mirui::render::raster::FillRule>>,
    stroke_path: Cell<u32>,
    blit: Cell<u32>,
    clear: Cell<u32>,
    draw_glyph_run: Cell<u32>,
    draw_posed_glyph_run: Cell<u32>,
    flush: Cell<u32>,
    flush_error: Cell<Option<RenderError>>,
    fill_rect: Cell<u32>,
    stroke_rect: Cell<u32>,
    draw_line: Cell<u32>,
    draw_arc: Cell<u32>,
}

struct Dummy {
    counts: Counts,
}

impl Dummy {
    fn new() -> Self {
        Self {
            counts: Counts::default(),
        }
    }
}

impl Canvas for Dummy {
    fn fill_path(
        &mut self,
        _: &Path,
        _: &Rect,
        _: &Paint,
        _: u8,
        fill_rule: ::mirui::render::raster::FillRule,
    ) {
        self.counts.fill_path.set(self.counts.fill_path.get() + 1);
        self.counts.fill_rule.set(Some(fill_rule));
    }
    fn stroke_path(
        &mut self,
        _: &Path,
        _: &Rect,
        _: Fixed,
        _: &Paint,
        _: u8,
        _: ::mirui::render::raster::LineCap,
        _: ::mirui::render::raster::LineJoin,
        _: ::mirui::types::Fixed,
        _: &[Fixed],
    ) {
        self.counts
            .stroke_path
            .set(self.counts.stroke_path.get() + 1);
    }
    fn blit(
        &mut self,
        _: &Texture,
        _: &Rect,
        _: Point,
        _: Point,
        _: &Rect,
        _: u8,
        _: Fixed,
        _: CompositeMode,
    ) {
        self.counts.blit.set(self.counts.blit.get() + 1);
    }
    fn clear(&mut self, _: &mirui::types::PhysicalRect, _: &Color) {
        self.counts.clear.set(self.counts.clear.get() + 1);
    }
    fn draw_glyph_run(
        &mut self,
        _: &Point,
        _: &[mirui::text::PositionedGlyph],
        _: &mirui::render::font::Font,
        _: &Rect,
        _: &Color,
        _: u8,
    ) {
        self.counts
            .draw_glyph_run
            .set(self.counts.draw_glyph_run.get() + 1);
    }
    fn draw_posed_glyph_run(
        &mut self,
        _: &Point,
        _: mirui::render::PosedGlyphs<'_>,
        _: &mirui::render::font::Font,
        _: &Rect,
        _: &Color,
        _: u8,
    ) {
        self.counts
            .draw_posed_glyph_run
            .set(self.counts.draw_posed_glyph_run.get() + 1);
    }
    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        self.counts.flush.set(self.counts.flush.get() + 1);
        self.counts.flush_error.get().map_or(Ok(()), Err)
    }
    // Override default impls so the counter actually gets hit without going
    // through fill_path / stroke_path.
    fn fill_rect(&mut self, _: &Rect, _: &Rect, _: &Color, _: Fixed, _: u8) {
        self.counts.fill_rect.set(self.counts.fill_rect.get() + 1);
    }
    fn stroke_rect(&mut self, _: &Rect, _: &Rect, _: Fixed, _: &Color, _: Fixed, _: u8) {
        self.counts
            .stroke_rect
            .set(self.counts.stroke_rect.get() + 1);
    }
    fn draw_line(&mut self, _: Point, _: Point, _: &Rect, _: Fixed, _: &Color, _: u8) {
        self.counts.draw_line.set(self.counts.draw_line.get() + 1);
    }
    fn draw_arc(
        &mut self,
        _: Point,
        _: Fixed,
        _: Fixed,
        _: Fixed,
        _: &Rect,
        _: Fixed,
        _: &Color,
        _: u8,
    ) {
        self.counts.draw_arc.set(self.counts.draw_arc.get() + 1);
    }
}

impl Renderer for Dummy {
    type TargetState = ();

    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        request.validate()?;
        if !request.projective.is_identity() {
            return Err(RenderError::Unsupported(RenderFeature::ProjectiveGeometry));
        }
        if !request.command.transform().is_identity() {
            return Err(RenderError::Unsupported(RenderFeature::AffineGeometry));
        }
        match request.command {
            mirui::render::DrawCommand::Fill { quad: Some(_), .. }
            | mirui::render::DrawCommand::Border { quad: Some(_), .. }
            | mirui::render::DrawCommand::Blit { quad: Some(_), .. } => {
                Err(RenderError::Unsupported(RenderFeature::ProjectiveGeometry))
            }
            mirui::render::DrawCommand::PushClip { .. } | mirui::render::DrawCommand::PopClip => {
                Err(RenderError::Unsupported(RenderFeature::PathClip))
            }
            mirui::render::DrawCommand::ApplyBlur { .. } => {
                Err(RenderError::Unsupported(RenderFeature::Blur))
            }
            _ => Ok(RenderRoute::Native),
        }
    }

    fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        let request = &draw.request();
        self.route(request)?;
        match request.command {
            mirui::render::DrawCommand::FillPath {
                path,
                paint,
                opa,
                fill_rule,
                ..
            } => self.fill_path(path, &request.clip, paint, *opa, *fill_rule),
            mirui::render::DrawCommand::Blit {
                pos,
                size,
                texture,
                opa,
                radius,
                composite,
                ..
            } => self.blit(
                texture,
                &Rect::new(0, 0, texture.width(), texture.height()),
                *pos,
                *size,
                &request.clip,
                *opa,
                *radius,
                *composite,
            ),
            _ => {}
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        Canvas::flush(self)
    }
}

#[derive(Default)]
struct EngineCounts {
    begin: u32,
    submit: u32,
    end: u32,
}

#[derive(Default)]
struct CountingEngine {
    counts: EngineCounts,
    reject_begin: bool,
}

impl<T: Renderer> RenderEngine<T> for CountingEngine {
    fn route(&self, target: &T, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        target.route(request)
    }

    fn begin(&mut self, _: &mut T) -> Result<(), RenderError> {
        self.counts.begin += 1;
        if self.reject_begin {
            Err(RenderError::BackendFailure)
        } else {
            Ok(())
        }
    }

    fn submit(
        &mut self,
        target: &mut T,
        draw: &::mirui::render::PreparedDraw<'_>,
    ) -> Result<(), RenderError> {
        self.counts.submit += 1;
        target.submit(draw)
    }

    fn end(&mut self, _: &mut T) {
        self.counts.end += 1;
    }
}

compose_backend! {
    pub struct Hybrid {
        sw: Dummy,
        gpu: CountingEngine,
    }
    route {
        default => sw,
        blit => gpu,
        fill_rect => gpu,
    }
}

fn fresh_hybrid() -> Hybrid<Dummy, CountingEngine> {
    Hybrid::new(Dummy::new(), CountingEngine::default())
}

#[test]
fn nested_composed_engines_preserve_physical_write_boundaries() {
    use mirui::types::PhysicalRect;
    let surface = Texture::owned(9, 5, ColorFormat::RGBA8888).unwrap();
    let mut software = mirui::render::SwRenderer::new(surface);
    software.viewport = mirui::types::Viewport::new(9, 5, Fixed::from_f32(1.5));
    let mut renderer = Hybrid::new(
        Hybrid::new(software, CountingEngine::default()),
        CountingEngine::default(),
    );
    let area = Rect::new(0, 0, 20, 20);
    let command = mirui::render::command::DrawCommand::Fill {
        area,
        transform: Transform::IDENTITY,
        quad: None,
        color: Color::rgb(20, 100, 200),
        radius: Fixed::ZERO,
        opa: 255,
    };
    renderer
        .draw_request(
            &DrawRequest::new(&command, area)
                .with_physical_clip(PhysicalRect::new(3, 1, 2, 3).unwrap()),
        )
        .unwrap();
    Renderer::flush(&mut renderer).unwrap();
    assert_eq!(renderer.gpu.counts.submit, 1);
    assert_eq!(renderer.sw.gpu.counts.submit, 1);
    let pixels = renderer.sw.sw.target.read_pixels().unwrap();
    for y in 0..5 {
        for x in 0..9 {
            let expected = if (3..5).contains(&x) && (1..4).contains(&y) {
                Color::rgb(20, 100, 200)
            } else {
                Color::rgba(0, 0, 0, 0)
            };
            assert_eq!(pixels.get_pixel(x, y), expected);
        }
    }
}

#[test]
fn composed_canvas_and_renderer_propagate_target_submission_errors() {
    let mut hybrid = fresh_hybrid();
    hybrid
        .sw
        .counts
        .flush_error
        .set(Some(RenderError::BackendFailure));
    assert_eq!(Canvas::flush(&mut hybrid), Err(RenderError::BackendFailure));
    assert_eq!(
        Renderer::flush(&mut hybrid),
        Err(RenderError::BackendFailure)
    );
    assert_eq!(hybrid.sw.counts.flush.get(), 2);
    hybrid.sw.counts.flush_error.set(None);
    Renderer::flush(&mut hybrid).unwrap();
    assert_eq!(hybrid.sw.counts.flush.get(), 3);
}

#[test]
fn renderer_preserves_nonzero_path_fill_rule() {
    use mirui::render::renderer::{DrawRequest, Renderer};

    let mut hybrid = fresh_hybrid();
    let path = Path::rect(0.into(), 0.into(), 4.into(), 4.into());
    let paint = Paint::Color(Color::rgb(0, 0, 0).into());
    let command = mirui::render::DrawCommand::FillPath {
        path: &path,
        transform: Transform::IDENTITY,
        paint: &paint,
        opa: 255,
        fill_rule: mirui::render::raster::FillRule::NonZero,
    };
    hybrid
        .draw_request(&DrawRequest::new(&command, zero_rect()))
        .unwrap();
    assert_eq!(
        hybrid.sw.counts.fill_rule.get(),
        Some(mirui::render::raster::FillRule::NonZero)
    );
}

#[test]
fn checked_renderer_rejects_commands_the_canvas_router_would_change() {
    use mirui::render::renderer::{DrawRequest, RenderError, RenderFeature, Renderer};

    let mut hybrid = fresh_hybrid();
    let clip = zero_rect();
    let command = mirui::render::DrawCommand::Fill {
        area: clip,
        transform: Transform::translate(Fixed::ONE, Fixed::ZERO),
        quad: None,
        color: Color::rgb(10, 20, 30),
        radius: Fixed::ZERO,
        opa: 255,
    };
    assert_eq!(
        hybrid.draw_request(&DrawRequest::new(&command, clip)),
        Err(RenderError::Unsupported(RenderFeature::AffineGeometry))
    );

    let command = mirui::render::DrawCommand::Fill {
        area: clip,
        transform: Transform::IDENTITY,
        quad: Some([
            Point::ZERO,
            Point::new(4, 0),
            Point::new(4, 4),
            Point::new(0, 4),
        ]),
        color: Color::rgb(10, 20, 30),
        radius: Fixed::ZERO,
        opa: 255,
    };
    assert_eq!(
        hybrid.draw_request(&DrawRequest::new(&command, clip)),
        Err(RenderError::Unsupported(RenderFeature::ProjectiveGeometry))
    );

    let command = mirui::render::DrawCommand::ApplyBlur {
        alpha: Fixed::ONE,
        region: clip,
    };
    assert_eq!(
        hybrid.draw_request(&DrawRequest::new(&command, clip)),
        Err(RenderError::Unsupported(RenderFeature::Blur))
    );
    assert_eq!(hybrid.sw.counts.fill_rule.get(), None);
    assert_eq!(hybrid.gpu.counts.begin, 0);
    assert_eq!(hybrid.gpu.counts.submit, 0);
    assert_eq!(hybrid.gpu.counts.end, 0);
}

fn zero_rect() -> Rect {
    Rect::new(0, 0, 4, 4)
}

fn dummy_texture_buf() -> Vec<u8> {
    vec![0u8; 4 * 4 * 4]
}

#[test]
fn default_methods_route_to_sw() {
    let mut h = fresh_hybrid();
    let path = Path::new();
    let rect = zero_rect();
    let color = Color::rgb(0, 0, 0);
    let paint = Paint::Color(color.into());

    h.fill_path(
        &path,
        &rect,
        &paint,
        255,
        ::mirui::render::raster::FillRule::EvenOdd,
    );
    h.stroke_path(
        &path,
        &rect,
        Fixed::ONE,
        &paint,
        255,
        ::mirui::render::raster::LineCap::Butt,
        ::mirui::render::raster::LineJoin::Miter,
        ::mirui::types::Fixed::from_int(4),
        &[],
    );
    let font = mirui::render::font::Font::default();
    h.draw_glyph_run(
        &Point::ZERO,
        &[mirui::text::PositionedGlyph::default()],
        &font,
        &rect,
        &color,
        255,
    );
    let positioned = [mirui::text::PositionedGlyph::default()];
    let frames = [textflow::placement::GlyphFrame::default()];
    h.draw_posed_glyph_run(
        &Point::ZERO,
        mirui::render::PosedGlyphs::new(&positioned, &frames).unwrap(),
        &font,
        &rect,
        &color,
        255,
    );
    Canvas::flush(&mut h).unwrap();

    assert_eq!(h.sw.counts.fill_path.get(), 1);
    assert_eq!(h.sw.counts.stroke_path.get(), 1);
    assert_eq!(h.sw.counts.draw_glyph_run.get(), 1);
    assert_eq!(h.sw.counts.draw_posed_glyph_run.get(), 1);
    assert_eq!(h.sw.counts.flush.get(), 1);
    assert_eq!(h.gpu.counts.submit, 0);
}

#[test]
fn direct_canvas_calls_stay_on_the_shared_target() {
    let mut h = fresh_hybrid();
    let mut buf = dummy_texture_buf();
    let tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let rect = zero_rect();
    let color = Color::rgb(0, 0, 0);

    h.blit(
        &tex,
        &rect,
        Point::ZERO,
        Point::ZERO,
        &rect,
        255,
        Fixed::ZERO,
        CompositeMode::SourceOver,
    );
    h.clear(&mirui::types::PhysicalRect::EMPTY, &color);
    h.fill_rect(&rect, &rect, &color, Fixed::ZERO, 255);

    assert_eq!(h.sw.counts.blit.get(), 1);
    assert_eq!(h.sw.counts.clear.get(), 1);
    assert_eq!(h.sw.counts.fill_rect.get(), 1);
    assert_eq!(h.gpu.counts.submit, 0);
}

#[test]
fn canvas_helpers_preserve_shared_target_overrides() {
    let mut h = fresh_hybrid();
    let rect = zero_rect();
    let color = Color::rgb(0, 0, 0);

    h.stroke_rect(&rect, &rect, Fixed::ONE, &color, Fixed::ZERO, 255);
    h.draw_line(Point::ZERO, Point::ZERO, &rect, Fixed::ONE, &color, 255);
    h.draw_arc(
        Point::ZERO,
        Fixed::from_int(4),
        Fixed::ZERO,
        Fixed::from_int(90),
        &rect,
        Fixed::ONE,
        &color,
        255,
    );

    assert_eq!(h.sw.counts.stroke_path.get(), 0);
    assert_eq!(h.sw.counts.stroke_rect.get(), 1);
    assert_eq!(h.sw.counts.draw_line.get(), 1);
    assert_eq!(h.sw.counts.draw_arc.get(), 1);
}

/// A backend that borrows a pixel buffer, giving it a real lifetime parameter
/// so we can prove the macro handles `BorrowedDummy<'fb>` as a generic type
/// argument without needing the Hybrid struct itself to declare `'fb`.
struct BorrowedDummy<'fb> {
    buf: &'fb mut [u8],
    fills: Cell<u32>,
    device: source_cells::Rc<()>,
    active: Option<source_cells::Rc<native_targets::Slot>>,
    fault: Option<native_targets::Fault>,
    poisoned: bool,
}

impl<'fb> BorrowedDummy<'fb> {
    fn new(buf: &'fb mut [u8]) -> Self {
        Self {
            buf,
            fills: Cell::new(0),
            device: source_cells::Rc::new(()),
            active: None,
            fault: None,
            poisoned: false,
        }
    }
}

impl<'fb> Canvas for BorrowedDummy<'fb> {
    fn fill_path(
        &mut self,
        _: &Path,
        _: &Rect,
        _: &Paint,
        _: u8,
        _: ::mirui::render::raster::FillRule,
    ) {
        // Touch the borrowed buffer so the lifetime actually matters at the
        // call site — otherwise `'fb` could be optimised away and the test
        // would be vacuous.
        if let Some(slot) = &self.active {
            slot.value.set(slot.value.get().wrapping_add(1));
            slot.alpha.set(255);
        } else if !self.buf.is_empty() {
            self.buf[0] = self.buf[0].wrapping_add(1);
        }
        self.fills.set(self.fills.get() + 1);
    }
    fn stroke_path(
        &mut self,
        _: &Path,
        _: &Rect,
        _: Fixed,
        _: &Paint,
        _: u8,
        _: ::mirui::render::raster::LineCap,
        _: ::mirui::render::raster::LineJoin,
        _: ::mirui::types::Fixed,
        _: &[Fixed],
    ) {
    }
    fn blit(
        &mut self,
        _: &Texture,
        _: &Rect,
        _: Point,
        _: Point,
        _: &Rect,
        _: u8,
        _: Fixed,
        _: CompositeMode,
    ) {
    }
    fn clear(&mut self, _: &mirui::types::PhysicalRect, _: &Color) {}
    fn draw_glyph_run(
        &mut self,
        _: &Point,
        _: &[mirui::text::PositionedGlyph],
        _: &mirui::render::font::Font,
        _: &Rect,
        _: &Color,
        _: u8,
    ) {
    }
    fn draw_posed_glyph_run(
        &mut self,
        _: &Point,
        _: mirui::render::PosedGlyphs<'_>,
        _: &mirui::render::font::Font,
        _: &Rect,
        _: &Color,
        _: u8,
    ) {
    }
    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        Ok(())
    }
}

impl Renderer for BorrowedDummy<'_> {
    type TargetState = Option<source_cells::Rc<native_targets::Slot>>;

    fn supports_offscreen(&self) -> bool {
        true
    }
    fn offscreen_format(&self) -> Option<ColorFormat> {
        Some(ColorFormat::RGBA8888)
    }

    fn plan_target(
        &self,
        layout: mirui::render::PlaneLayout,
    ) -> Result<Option<mirui::render::TargetPlan>, RenderError> {
        native_targets::plan(layout)
    }

    fn can_reuse_target(
        &self,
        target: &dyn mirui::render::BackendTarget,
        plan: &mirui::render::TargetPlan,
    ) -> Result<bool, RenderError> {
        native_targets::can_reuse(self, target, plan)
    }

    fn create_target(
        &mut self,
        plan: &mirui::render::TargetPlan,
    ) -> Result<Box<dyn mirui::render::BackendTarget>, RenderError> {
        native_targets::create(self, plan)
    }

    fn bind_target(
        &mut self,
        target: &mut dyn mirui::render::BackendTarget,
        _: mirui::types::Viewport,
        update: mirui::render::TargetUpdate,
        _: &mut [u8],
    ) -> Result<Self::TargetState, RenderError> {
        native_targets::bind(self, target, update)
    }

    fn restore_target(
        &mut self,
        saved: Self::TargetState,
        completed: bool,
    ) -> Result<(), RenderError> {
        native_targets::restore(self, saved, completed)
    }

    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        if self.poisoned {
            return Err(RenderError::InvalidScope);
        }
        request.validate()?;
        Ok(RenderRoute::Native)
    }

    fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        let request = &draw.request();
        self.route(request)?;
        if let mirui::render::DrawCommand::FillPath {
            path,
            paint,
            opa,
            fill_rule,
            ..
        } = request.command
        {
            self.fill_path(path, &request.clip, paint, *opa, *fill_rule);
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        native_targets::flush(self)
    }
}

struct PlainDummy;
impl Canvas for PlainDummy {
    fn fill_path(
        &mut self,
        _: &Path,
        _: &Rect,
        _: &Paint,
        _: u8,
        _: ::mirui::render::raster::FillRule,
    ) {
    }
    fn stroke_path(
        &mut self,
        _: &Path,
        _: &Rect,
        _: Fixed,
        _: &Paint,
        _: u8,
        _: ::mirui::render::raster::LineCap,
        _: ::mirui::render::raster::LineJoin,
        _: ::mirui::types::Fixed,
        _: &[Fixed],
    ) {
    }
    fn blit(
        &mut self,
        _: &Texture,
        _: &Rect,
        _: Point,
        _: Point,
        _: &Rect,
        _: u8,
        _: Fixed,
        _: CompositeMode,
    ) {
    }
    fn clear(&mut self, _: &mirui::types::PhysicalRect, _: &Color) {}
    fn draw_glyph_run(
        &mut self,
        _: &Point,
        _: &[mirui::text::PositionedGlyph],
        _: &mirui::render::font::Font,
        _: &Rect,
        _: &Color,
        _: u8,
    ) {
    }
    fn draw_posed_glyph_run(
        &mut self,
        _: &Point,
        _: mirui::render::PosedGlyphs<'_>,
        _: &mirui::render::font::Font,
        _: &Rect,
        _: &Color,
        _: u8,
    ) {
    }
    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        Ok(())
    }
}

impl<'a> RenderEngine<BorrowedDummy<'a>> for PlainDummy {
    fn route(
        &self,
        target: &BorrowedDummy<'_>,
        request: &DrawRequest<'_, '_>,
    ) -> Result<RenderRoute, RenderError> {
        target.route(request)
    }

    fn submit(
        &mut self,
        target: &mut BorrowedDummy<'_>,
        draw: &::mirui::render::PreparedDraw<'_>,
    ) -> Result<(), RenderError> {
        target.submit(draw)
    }
}

compose_backend! {
    pub struct HybridWithLifetime {
        borrowed: BorrowedDummy,
        plain: PlainDummy,
    }
    route {
        default => borrowed,
        blit => plain,
    }
}

#[test]
fn hybrid_is_a_renderer_and_dispatches_drawcommands() {
    // Verifies the Renderer impl the macro emits alongside Canvas.
    // Sending a DrawCommand::Blit should reach the field that owns `blit`
    // in the route table.
    use mirui::render::DrawCommand;
    use mirui::render::renderer::{DrawRequest, Renderer};

    let mut h = fresh_hybrid();
    let mut buf = dummy_texture_buf();
    let tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let rect = zero_rect();

    let command = DrawCommand::Blit {
        pos: Point::ZERO,
        size: Point::new(Fixed::from_int(4), Fixed::from_int(4)),
        transform: Transform::IDENTITY,
        quad: None,
        texture: &tex,
        src_rect: None,
        opa: 255,
        radius: Fixed::ZERO,
        composite: mirui::render::CompositeMode::SourceOver,
    };
    h.draw_request(&DrawRequest::new(&command, rect)).unwrap();

    assert_eq!(h.sw.counts.blit.get(), 1);
    assert_eq!(h.gpu.counts.begin, 1);
    assert_eq!(h.gpu.counts.submit, 1);
    assert_eq!(h.gpu.counts.end, 1);
}

#[test]
fn engine_begin_failure_refuses_before_target_submission() {
    let mut h = fresh_hybrid();
    h.gpu.reject_begin = true;
    let mut buf = dummy_texture_buf();
    let tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let rect = zero_rect();
    let command = mirui::render::DrawCommand::Blit {
        pos: Point::ZERO,
        size: Point::new(4, 4),
        transform: Transform::IDENTITY,
        quad: None,
        texture: &tex,
        src_rect: None,
        opa: 255,
        radius: Fixed::ZERO,
        composite: CompositeMode::SourceOver,
    };

    assert_eq!(
        h.draw_request(&DrawRequest::new(&command, rect)),
        Err(RenderError::BackendFailure)
    );
    assert_eq!(h.gpu.counts.begin, 1);
    assert_eq!(h.gpu.counts.submit, 0);
    assert_eq!(h.gpu.counts.end, 0);
    assert_eq!(h.sw.counts.blit.get(), 0);
}

#[test]
fn hybrid_accepts_backend_with_lifetime_parameter() {
    let mut buf = [0u8; 8];
    let borrowed = BorrowedDummy::new(&mut buf);
    let plain = PlainDummy;

    // The hybrid type itself takes two generic parameters — no lifetime on
    // Hybrid, the borrow in BorrowedDummy<'_> gets threaded through the
    // generic slot.
    let mut h: HybridWithLifetime<BorrowedDummy<'_>, PlainDummy> =
        HybridWithLifetime::new(borrowed, plain);

    let rect = Rect::new(0, 0, 4, 4);
    let path = Path::new();
    let paint = Paint::Color(Color::rgb(0, 0, 0).into());
    h.fill_path(
        &path,
        &rect,
        &paint,
        255,
        ::mirui::render::raster::FillRule::EvenOdd,
    );

    assert_eq!(h.borrowed.fills.get(), 1);
    // Side effect through the borrowed slice proves the lifetime really is
    // being honoured end-to-end.
    assert_eq!(h.borrowed.buf[0], 1);
}
