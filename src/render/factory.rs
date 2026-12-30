use super::backends::sw::{NoopBlitter, PixelBlitter, SwBandRenderer, SwScratch};
use super::band::BandStripIter;
use super::canvas::Canvas;
use super::projective_fallback::ProjectiveFallback;
use super::renderer::{RenderError, RenderFeature, Renderer};
use super::texture::{ColorFormat, Texture};
use super::{SwQuality, SwRasterizer, SwRenderer};
use crate::core::reactive::PaintRequestScope;
use crate::ecs::{Entity, World};
use crate::surface::{BackbufferPersistence, BandAccess, FramebufferAccess, Surface};
use crate::types::{Color, PhysicalRect, Rect, Viewport};
use crate::ui::offscreen::WidgetTexture;
use crate::ui::outputs::{OutputBatch, Outputs};
use crate::ui::render_system;

#[inline]
fn sample_clock(clock_ns: Option<fn() -> u64>) -> Option<u64> {
    clock_ns.map(|clock| clock())
}

/// Stage within frame presentation where an error occurred.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PresentPhase {
    /// Failed while drawing commands or submitting to the renderer.
    Render,
    /// Failed while flushing, committing, or mirroring the surface.
    Flush,
}

/// Monotonic timestamps recorded at phase boundaries during
/// [`RendererFactory::present_frame`] or [`RendererFactory::snapshot_frame`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PresentTimings {
    /// Clock reading when rendering finished and surface flush began.
    pub render_end_ns: Option<u64>,
    /// Clock reading when surface commit finished.
    pub flush_end_ns: Option<u64>,
}

/// Presentation failure annotated with the phase where it happened.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PresentError {
    pub phase: PresentPhase,
    pub error: RenderError,
    pub timings: PresentTimings,
}

impl PresentError {
    #[inline]
    pub const fn render(error: RenderError, render_end_ns: Option<u64>) -> Self {
        Self {
            phase: PresentPhase::Render,
            error,
            timings: PresentTimings {
                render_end_ns,
                flush_end_ns: None,
            },
        }
    }

    #[inline]
    pub const fn flush(
        error: RenderError,
        render_end_ns: Option<u64>,
        flush_end_ns: Option<u64>,
    ) -> Self {
        Self {
            phase: PresentPhase::Flush,
            error,
            timings: PresentTimings {
                render_end_ns,
                flush_end_ns,
            },
        }
    }
}

/// RAII guard representing an accepted [`Surface::begin_flush`] scope.
///
/// Dropping an active guard without a fully successful [`Self::finish`] or
/// [`Self::finish_with`] calls [`Surface::abort_flush`] once — including when
/// `end_flush()`, the post-commit hook, or stack unwinding fails.
#[must_use = "call finish() or finish_with() to commit the frame"]
pub struct ActiveFlush<'a, B: Surface> {
    backend: &'a mut B,
    active: bool,
}

impl<'a, B: Surface> ActiveFlush<'a, B> {
    /// Call [`Surface::begin_flush`] and wrap `backend` in an active flush guard.
    ///
    /// If `begin_flush()` fails, `abort_flush()` is called once before
    /// returning the error.
    pub fn begin(backend: &'a mut B) -> Result<Self, RenderError> {
        if let Err(error) = backend.begin_flush() {
            backend.abort_flush();
            return Err(error);
        }
        Ok(Self {
            backend,
            active: true,
        })
    }

    /// Borrow the underlying surface.
    #[inline]
    pub fn backend(&self) -> &B {
        self.backend
    }

    /// Mutably borrow the underlying surface while this flush scope is active.
    #[inline]
    pub fn backend_mut(&mut self) -> &mut B {
        self.backend
    }

    /// Commit the frame via [`Surface::end_flush`] and then execute
    /// `post_commit` (such as multi-buffer mirroring).
    ///
    /// The guard is disarmed **only after both** `end_flush()` and
    /// `post_commit` return `Ok(())`. Any error leaves the guard armed so
    /// [`Drop`] calls [`Surface::abort_flush`] once.
    pub fn finish_with(
        mut self,
        post_commit: impl FnOnce(&mut B) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        self.backend.end_flush()?;
        post_commit(self.backend)?;
        self.active = false;
        Ok(())
    }

    /// Commit the frame via [`Surface::end_flush`].
    pub fn finish(self) -> Result<(), RenderError> {
        self.finish_with(|_| Ok(()))
    }
}

impl<B: Surface> Drop for ActiveFlush<'_, B> {
    fn drop(&mut self) {
        if self.active {
            self.active = false;
            self.backend.abort_flush();
        }
    }
}

/// Prepared frame paint closure context shared across full-frame and
/// strip-by-strip band presentation.
///
/// Created once per frame after `PaintPhaseHosts::before_paint` so offscreen
/// output batching runs once per frame rather than once per band strip.
pub struct FramePaintContext<'a> {
    world: &'a World,
    root: Entity,
    viewport: Viewport,
    requests: &'a PaintRequestScope,
    root_hidden: bool,
    always_clear: bool,
    clear_color: Color,
    paint_scratch: &'a mut render_system::PaintWalkScratch,
    _outputs_batch: Option<OutputBatch<'a, WidgetTexture>>,
}

impl<'a> FramePaintContext<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        world: &'a World,
        root: Entity,
        viewport: Viewport,
        requests: &'a PaintRequestScope,
        root_hidden: bool,
        always_clear: bool,
        clear_color: Color,
        paint_scratch: &'a mut render_system::PaintWalkScratch,
    ) -> Self {
        let outputs_batch = world
            .resource::<Outputs<WidgetTexture>>()
            .map(Outputs::begin_batch);
        Self {
            world,
            root,
            viewport,
            requests,
            root_hidden,
            always_clear,
            clear_color,
            paint_scratch,
            _outputs_batch: outputs_batch,
        }
    }

    #[inline]
    pub(crate) const fn render_span_name(&self) -> &'static str {
        if self.always_clear {
            "frame.render"
        } else {
            "frame.render_region"
        }
    }

    /// Paint a single physical region (such as one band strip) into `renderer`.
    fn paint_single_region(
        &mut self,
        renderer: &mut (impl Renderer + Canvas),
        area: PhysicalRect,
    ) -> Result<(), RenderError> {
        if self.root_hidden {
            renderer.clear(&area, &self.clear_color);
            return Ok(());
        }
        if let Some(snapshot) = self.world.resource::<render_system::LayoutSnapshot>() {
            render_system::render_single_region_cached(
                self.world,
                snapshot,
                area,
                &self.viewport,
                renderer,
                self.requests,
                self.always_clear,
                self.clear_color,
                self.paint_scratch,
            )
        } else {
            render_regions_fallback(
                self.world,
                self.root,
                &self.viewport,
                &[area],
                renderer,
                self.requests,
                self.clear_color,
                self.paint_scratch,
            )
        }
    }

    /// Paint the requested physical regions into `renderer`.
    pub fn paint_regions(
        &mut self,
        renderer: &mut (impl Renderer + Canvas),
        regions: &[PhysicalRect],
    ) -> Result<(), RenderError> {
        if self.root_hidden {
            for &area in regions {
                renderer.clear(&area, &self.clear_color);
            }
            return Ok(());
        }
        if let Some(snapshot) = self.world.resource::<render_system::LayoutSnapshot>() {
            if self.always_clear {
                let (lw, lh) = self.viewport.logical_size();
                let bounds = Rect::new(0, 0, lw, lh);
                for &area in regions {
                    renderer.clear(&area, &self.clear_color);
                    let Some(rect) = self.viewport.logical_cover(area).intersect(&bounds) else {
                        continue;
                    };
                    render_system::render_region_cached(
                        self.world,
                        snapshot,
                        &rect,
                        renderer,
                        self.requests,
                        Some(area),
                        self.paint_scratch,
                    )?;
                }
                Ok(())
            } else {
                render_system::render_regions_cached(
                    self.world,
                    snapshot,
                    regions,
                    &self.viewport,
                    renderer,
                    self.requests,
                    self.clear_color,
                    self.paint_scratch,
                )
            }
        } else {
            render_regions_fallback(
                self.world,
                self.root,
                &self.viewport,
                regions,
                renderer,
                self.requests,
                self.clear_color,
                self.paint_scratch,
            )
        }
    }
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn render_regions_fallback(
    world: &World,
    root: Entity,
    transform: &Viewport,
    regions: &[PhysicalRect],
    renderer: &mut (impl Renderer + Canvas),
    requests: &PaintRequestScope,
    clear_color: Color,
    paint_scratch: &mut render_system::PaintWalkScratch,
) -> Result<(), RenderError> {
    let (width, height) = transform.logical_size();
    let bounds = Rect::new(0, 0, width, height);
    for &area in regions {
        renderer.clear(&area, &clear_color);
        let Some(rect) = transform.logical_cover(area).intersect(&bounds) else {
            continue;
        };
        render_system::render_region_in_batch(
            world,
            root,
            transform,
            &rect,
            renderer,
            requests,
            Some(area),
            paint_scratch,
        )?;
    }
    Ok(())
}

/// Drives frame presentation and readback for a concrete [`Surface`] backend.
///
/// Full-frame backends implement [`FullFrameFactory`] alongside this trait and
/// delegate `present_frame` / `snapshot_frame` to [`present_full_frame`] /
/// [`snapshot_full_frame`]. Band-rendered backends implement
/// [`BandRendererMaker`] and delegate `present_frame` to [`present_band_frame`].
pub trait RendererFactory<B: Surface> {
    /// Whether this factory enables projective drawing. A custom backend
    /// can leave this unknown when support varies per target or command.
    fn supports_projective(&self) -> Option<bool> {
        None
    }

    /// Whether this factory supports in-place scroll blits on its target.
    /// Defaults to `false`.
    fn supports_scroll_blit(&self) -> bool {
        false
    }

    /// Whether this factory can copy scroll transfers directly from the
    /// immediately preceding presented frame (`N - 1`) into the current
    /// backbuffer (`N`) on [`BackbufferPersistence::DoubleBuffered`] surfaces.
    fn supports_prev_frame_scroll_blit(&self, _backend: &B) -> bool {
        false
    }

    /// Whether this factory snaps axis-aligned primitives to integer physical
    /// pixels (e.g. `SwQuality::CRISP`). Used by scroll motion to align
    /// published scroll offsets to physical pixels so scroll blits stay active
    /// during inertial deceleration.
    fn snap_pixels(&self) -> bool {
        false
    }

    /// Whether this factory retains a complete frame target capable of
    /// [`crate::app::App::snapshot`]. Defaults to `true`; band factories
    /// override this to `false`.
    fn supports_snapshot(&self) -> bool {
        true
    }

    /// Optionally prepare reusable raster storage for bounded text runs.
    /// The extent is in logical pixels, and `retained_runs` counts bounded
    /// text widgets already constructed in the app. Backends may ignore it.
    fn prepare_text_raster_scratch(
        &mut self,
        _viewport: &Viewport,
        _max_logical_width: u16,
        _max_logical_height: u16,
        _retained_runs: usize,
    ) -> Result<(), RenderError> {
        Ok(())
    }

    /// Mirror the accepted frame's physical redraw areas into writable inactive slots. Apply the plan's scroll shifts before copying `redraw`; logical `plan.rects` describe pending damage, not the final write coverage.
    /// Default no-op — only multi-buffer CPU backends override.
    fn mirror_buffers(
        &mut self,
        _backend: &mut B,
        _plan: &crate::ui::dirty::DirtyRegions,
        _redraw: &[PhysicalRect],
        _transform: &Viewport,
    ) -> Result<(), RenderError> {
        Ok(())
    }

    /// Render the scheduled physical damage regions and present them through
    /// `flush`.
    #[allow(clippy::too_many_arguments)]
    fn present_frame(
        &mut self,
        flush: ActiveFlush<'_, B>,
        viewport: &Viewport,
        plan: &crate::ui::dirty::DirtyRegions,
        physical: &[PhysicalRect],
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
    ) -> Result<PresentTimings, PresentError>;

    /// Render a full frame, invoke `readback` before releasing the target, and
    /// complete presentation.
    ///
    /// Outer `Err(PresentError)` indicates drawing or presentation failure;
    /// inner `Err(RenderError)` indicates a readback error after the frame
    /// itself was presented successfully.
    #[allow(clippy::too_many_arguments)]
    fn snapshot_frame<R>(
        &mut self,
        _flush: ActiveFlush<'_, B>,
        _viewport: &Viewport,
        _plan: &crate::ui::dirty::DirtyRegions,
        _area: PhysicalRect,
        clock_ns: Option<fn() -> u64>,
        _paint: &mut FramePaintContext<'_>,
        _readback: impl FnOnce(&mut dyn Renderer, &Viewport) -> Result<R, RenderError>,
    ) -> Result<(PresentTimings, Result<R, RenderError>), PresentError>
    where
        Self: Sized,
    {
        Err(PresentError::render(
            RenderError::Unsupported(RenderFeature::Readback),
            sample_clock(clock_ns),
        ))
    }

    /// Releases reconstructible renderer caches after a platform memory warning.
    fn trim_memory(&mut self) {}

    /// Optional cache inspection hook. Factories without internal caches leave this empty.
    fn visit_caches(
        &self,
        _visit: &mut dyn FnMut(&'static str, &dyn crate::core::cache::CacheInspect),
    ) {
    }

    /// Optional default font manager paired with this renderer when [`crate::app::AppBuilder::fonts`]
    /// is not supplied explicitly. Pixel renderers keep `None` (embedded MIRX bitmap font);
    /// symbolic / cell-grid renderers (such as TUI) supply their matching font manager.
    fn default_fonts(&self) -> Option<crate::render::font::FontManager> {
        None
    }
}

/// Zero-HRTB construction trait for factories that produce one full-frame
/// renderer per frame.
pub trait FullFrameFactory<B: Surface>: RendererFactory<B> {
    type Renderer<'a>: Renderer + Canvas
    where
        Self: 'a,
        B: 'a;

    fn make<'a>(&'a mut self, backend: &'a mut B, transform: &Viewport) -> Self::Renderer<'a>;

    /// Fallible renderer construction used by [`present_full_frame`] and
    /// [`snapshot_full_frame`]. Defaults to [`Self::make`]; software
    /// framebuffer factories override this to call
    /// [`FramebufferAccess::try_framebuffer`].
    fn try_make<'a>(
        &'a mut self,
        backend: &'a mut B,
        transform: &Viewport,
    ) -> Result<Self::Renderer<'a>, RenderError> {
        Ok(self.make(backend, transform))
    }
}

/// Standard full-frame presentation loop for any [`FullFrameFactory`].
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub fn present_full_frame<B: Surface, F: FullFrameFactory<B>>(
    factory: &mut F,
    flush: ActiveFlush<'_, B>,
    viewport: &Viewport,
    plan: &crate::ui::dirty::DirtyRegions,
    physical: &[PhysicalRect],
    clock_ns: Option<fn() -> u64>,
    paint: &mut FramePaintContext<'_>,
) -> Result<PresentTimings, PresentError> {
    present_full_frame_with_shifts(
        factory, flush, viewport, plan, physical, clock_ns, paint, true,
    )
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn present_full_frame_with_shifts<B: Surface, F: FullFrameFactory<B>>(
    factory: &mut F,
    mut flush: ActiveFlush<'_, B>,
    viewport: &Viewport,
    plan: &crate::ui::dirty::DirtyRegions,
    physical: &[PhysicalRect],
    clock_ns: Option<fn() -> u64>,
    paint: &mut FramePaintContext<'_>,
    apply_in_place_shifts: bool,
) -> Result<PresentTimings, PresentError> {
    {
        let _render_span = crate::core::perf::is_enabled()
            .then(|| crate::core::perf::enter(paint.render_span_name()));
        let mut renderer = match factory.try_make(flush.backend_mut(), viewport) {
            Ok(renderer) => renderer,
            Err(error) => return Err(PresentError::render(error, sample_clock(clock_ns))),
        };
        let render_result = (|| {
            if apply_in_place_shifts {
                for sop in &plan.shifts {
                    renderer.scroll_target_region(&sop.area, sop.dx, sop.dy)?;
                }
            }
            paint.paint_regions(&mut renderer, physical)?;
            Renderer::flush(&mut renderer)
        })();
        if let Err(error) = render_result {
            return Err(PresentError::render(error, sample_clock(clock_ns)));
        }
    }
    let render_end_ns = sample_clock(clock_ns);
    let flush_result = (|| {
        crate::trace_span!("frame.flush");
        let is_visible_shift = |sop: &crate::ui::dirty::RegionShift| {
            sop.dx != crate::types::Fixed::ZERO || sop.dy != crate::types::Fixed::ZERO
        };
        // A scrolled area is flushed whole, so damage inside it needs
        // no second transfer, and neither does a scrolled area that
        // damage around it has already sent. Zero-delta backbuffer
        // catch-up copies do not change pixels on the display.
        let in_scrolled = |area: PhysicalRect| {
            plan.shifts.iter().any(|sop| {
                is_visible_shift(sop)
                    && viewport
                        .physical_rect(sop.area)
                        .is_some_and(|scrolled| scrolled.intersection(area) == Some(area))
            })
        };
        for &area in physical {
            if in_scrolled(area) {
                continue;
            }
            flush.backend_mut().flush(area)?;
        }
        for sop in &plan.shifts {
            if !is_visible_shift(sop) {
                continue;
            }
            if let Some(scrolled) = viewport.physical_rect(sop.area) {
                let sent = physical.iter().any(|&area| {
                    !in_scrolled(area) && area.intersection(scrolled) == Some(scrolled)
                });
                if !sent {
                    flush.backend_mut().flush(scrolled)?;
                }
            }
        }
        flush.finish_with(|backend| factory.mirror_buffers(backend, plan, physical, viewport))
    })();
    let flush_end_ns = sample_clock(clock_ns);
    if let Err(error) = flush_result {
        return Err(PresentError::flush(error, render_end_ns, flush_end_ns));
    }
    Ok(PresentTimings {
        render_end_ns,
        flush_end_ns,
    })
}

/// Standard full-frame snapshot presentation loop for any [`FullFrameFactory`].
#[allow(clippy::too_many_arguments)]
pub fn snapshot_full_frame<B: Surface, F: FullFrameFactory<B>, R>(
    factory: &mut F,
    mut flush: ActiveFlush<'_, B>,
    viewport: &Viewport,
    plan: &crate::ui::dirty::DirtyRegions,
    area: PhysicalRect,
    clock_ns: Option<fn() -> u64>,
    paint: &mut FramePaintContext<'_>,
    readback: impl FnOnce(&mut dyn Renderer, &Viewport) -> Result<R, RenderError>,
) -> Result<(PresentTimings, Result<R, RenderError>), PresentError> {
    let readback_result = {
        crate::trace_span!("frame.render");
        let mut renderer = match factory.try_make(flush.backend_mut(), viewport) {
            Ok(renderer) => renderer,
            Err(error) => return Err(PresentError::render(error, sample_clock(clock_ns))),
        };
        if let Err(error) = paint.paint_regions(&mut renderer, &[area]) {
            return Err(PresentError::render(error, sample_clock(clock_ns)));
        }
        let readback_output = readback(&mut renderer, viewport);
        if let Err(error) = Renderer::flush(&mut renderer) {
            return Err(PresentError::render(error, sample_clock(clock_ns)));
        }
        readback_output
    };
    let render_end_ns = sample_clock(clock_ns);
    let flush_result = (|| {
        crate::trace_span!("frame.flush");
        flush.backend_mut().flush(area)?;
        flush.finish_with(|backend| factory.mirror_buffers(backend, plan, &[area], viewport))
    })();
    let flush_end_ns = sample_clock(clock_ns);
    if let Err(error) = flush_result {
        return Err(PresentError::flush(error, render_end_ns, flush_end_ns));
    }
    Ok((
        PresentTimings {
            render_end_ns,
            flush_end_ns,
        },
        readback_result,
    ))
}

/// Zero-HRTB construction trait for factories that render one physical strip
/// at a time into a [`BandAccess`] surface.
pub trait BandRendererMaker {
    type Renderer<'a>: Renderer + Canvas
    where
        Self: 'a;

    /// Prepare reusable per-frame scratch storage once before iterating strips.
    fn prepare_band_frame(&mut self, _viewport: &Viewport, _band_capacity_pixels: usize) {}

    /// Construct a strip renderer covering `band_area` backed by tightly packed
    /// `pixels` (`format`).
    fn make_band<'a>(
        &'a mut self,
        pixels: &'a mut [u8],
        band_area: PhysicalRect,
        format: ColorFormat,
        viewport: &Viewport,
    ) -> Result<Self::Renderer<'a>, RenderError>;
}

/// Standard band-rendered presentation loop for any [`BandRendererMaker`] and
/// [`BandAccess`] surface.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub fn present_band_frame<B: BandAccess, M: BandRendererMaker>(
    maker: &mut M,
    mut flush: ActiveFlush<'_, B>,
    viewport: &Viewport,
    physical: &[PhysicalRect],
    clock_ns: Option<fn() -> u64>,
    paint: &mut FramePaintContext<'_>,
) -> Result<PresentTimings, PresentError> {
    let cap_pixels = flush.backend().band_capacity_pixels();
    if cap_pixels == 0 {
        return Err(PresentError::render(
            RenderError::InvalidGeometry,
            sample_clock(clock_ns),
        ));
    }
    maker.prepare_band_frame(viewport, cap_pixels);
    let mut render_end_ns = None;
    for &region in physical {
        let mut strips = BandStripIter::new(region, cap_pixels);
        while let Some(strip) = strips.next_strip() {
            let slot = {
                let band = match flush.backend_mut().acquire_band(strip) {
                    Ok(band) => band,
                    Err(error) => {
                        let now = sample_clock(clock_ns);
                        return Err(PresentError::flush(error, render_end_ns.or(now), now));
                    }
                };
                let slot = band.slot;
                let format = band.format;
                let pixels = band.into_pixels_mut();
                let _render_span = crate::core::perf::is_enabled()
                    .then(|| crate::core::perf::enter(paint.render_span_name()));
                let mut renderer = match maker.make_band(pixels, strip, format, viewport) {
                    Ok(renderer) => renderer,
                    Err(error) => return Err(PresentError::render(error, sample_clock(clock_ns))),
                };
                let painted = paint
                    .paint_single_region(&mut renderer, strip)
                    .and_then(|()| Renderer::flush(&mut renderer));
                if let Err(error) = painted {
                    return Err(PresentError::render(error, sample_clock(clock_ns)));
                }
                slot
            };
            render_end_ns = sample_clock(clock_ns);
            if let Err(error) = flush.backend_mut().submit_band(slot, strip) {
                return Err(PresentError::flush(
                    error,
                    render_end_ns,
                    sample_clock(clock_ns),
                ));
            }
        }
    }
    let render_end_ns = render_end_ns.or_else(|| sample_clock(clock_ns));
    let flush_result = {
        crate::trace_span!("frame.flush");
        flush.finish()
    };
    let flush_end_ns = sample_clock(clock_ns);
    if let Err(error) = flush_result {
        return Err(PresentError::flush(error, render_end_ns, flush_end_ns));
    }
    Ok(PresentTimings {
        render_end_ns,
        flush_end_ns,
    })
}

/// Shared configuration interface for software rasterizer factories
/// ([`SwRendererFactory`] and [`SwBandRendererFactory`]).
pub trait SoftwareFactory: Sized {
    fn affine() -> Self;
    fn projective() -> Self;
    fn from_rasterizer(rasterizer: SwRasterizer) -> Self;
    fn rasterizer(&self) -> SwRasterizer;
    fn quality(&self) -> SwQuality;
    fn with_quality(self, quality: SwQuality) -> Self;
}

/// Declares the default [`RendererFactory`] paired with a [`Surface`].
///
/// Surfaces implementing this trait can be passed directly to [`crate::app::App::new`]
/// or [`crate::app::App::builder`] without explicitly naming a factory.
pub trait DefaultRenderer: Surface + Sized {
    type Factory: RendererFactory<Self>;

    fn default_renderer(&self) -> Self::Factory;
}

/// Surfaces whose default renderer accepts an opt-in software [`ProjectiveFallback`]
/// workspace for 3D perspective drawing.
pub trait ProjectiveFallbackSurface: Surface + Sized {
    type FallbackFactory<S>: RendererFactory<Self>
    where
        S: AsRef<[u8]> + AsMut<[u8]>;

    fn projective_fallback_renderer<S: AsRef<[u8]> + AsMut<[u8]>>(
        &self,
        fallback: ProjectiveFallback<S>,
    ) -> Self::FallbackFactory<S>;
}

/// Default factory that retains software path and clip scratch across frames
/// for any backend exposing a CPU framebuffer, with an optional inline
/// [`PixelBlitter`] for hardware/SIMD 2D fills and blits.
pub struct SwRendererFactory<B: PixelBlitter = NoopBlitter> {
    scratch: SwScratch,
    rasterizer: SwRasterizer,
    blitter: B,
}

impl SwRendererFactory {
    /// Select software rendering without 3D perspective projection. Rotations,
    /// translations, scales and explicit quads remain available, while 3D
    /// projection code can be dead-code eliminated on small targets.
    pub fn affine() -> Self {
        Self::from_rasterizer(SwRasterizer::AFFINE)
    }

    /// Select software rendering with 3D perspective projection support.
    pub fn projective() -> Self {
        Self::from_rasterizer(SwRasterizer::PROJECTIVE)
    }

    /// Construct a software framebuffer factory backed by an explicit [`SwRasterizer`].
    #[inline(always)]
    pub fn from_rasterizer(rasterizer: SwRasterizer) -> Self {
        Self {
            scratch: SwScratch::new(),
            rasterizer,
            blitter: NoopBlitter,
        }
    }

    /// Platform default software factory: [`Self::projective`] with `std`,
    /// [`Self::affine`] on `no_std`.
    pub fn platform_default() -> Self {
        #[cfg(feature = "std")]
        {
            Self::projective()
        }
        #[cfg(not(feature = "std"))]
        {
            Self::affine()
        }
    }
}

impl<B: PixelBlitter> SwRendererFactory<B> {
    /// Configure per-primitive software rasterization quality switches.
    pub fn with_quality(mut self, quality: SwQuality) -> Self {
        self.rasterizer = self.rasterizer.with_quality(quality);
        self
    }

    /// Configure a bounded, zero-fragmentation A8 coverage cache for rasterized
    /// axis-aligned SDF glyphs (`0` disables caching and allocates zero bytes).
    pub fn with_sdf_cache_bytes(mut self, bytes: usize) -> Self {
        self.scratch.configure_sdf_cache(bytes);
        self
    }

    /// Attach a 2D hardware or SIMD [`PixelBlitter`] inline with zero heap allocation.
    pub fn with_blitter<Next: PixelBlitter>(self, blitter: Next) -> SwRendererFactory<Next> {
        SwRendererFactory {
            scratch: self.scratch,
            rasterizer: self.rasterizer,
            blitter,
        }
    }

    /// Borrow the attached [`PixelBlitter`].
    #[inline]
    pub const fn blitter(&self) -> &B {
        &self.blitter
    }

    /// Mutably borrow the attached [`PixelBlitter`].
    #[inline]
    pub fn blitter_mut(&mut self) -> &mut B {
        &mut self.blitter
    }

    /// Active software rasterizer configuration.
    pub const fn rasterizer(&self) -> SwRasterizer {
        self.rasterizer
    }

    /// Active per-primitive software quality settings.
    pub const fn quality(&self) -> SwQuality {
        self.rasterizer.quality()
    }
}

impl Default for SwRendererFactory {
    fn default() -> Self {
        Self::platform_default()
    }
}

impl SoftwareFactory for SwRendererFactory {
    #[inline(always)]
    fn affine() -> Self {
        Self::affine()
    }

    #[inline(always)]
    fn projective() -> Self {
        Self::projective()
    }

    #[inline(always)]
    fn from_rasterizer(rasterizer: SwRasterizer) -> Self {
        Self::from_rasterizer(rasterizer)
    }

    #[inline(always)]
    fn rasterizer(&self) -> SwRasterizer {
        Self::rasterizer(self)
    }

    #[inline(always)]
    fn quality(&self) -> SwQuality {
        Self::quality(self)
    }

    #[inline(always)]
    fn with_quality(self, quality: SwQuality) -> Self {
        Self::with_quality(self, quality)
    }
}

impl<S: FramebufferAccess, B: PixelBlitter> FullFrameFactory<S> for SwRendererFactory<B> {
    type Renderer<'a>
        = SwRenderer<'a>
    where
        Self: 'a,
        S: 'a;

    fn make<'a>(&'a mut self, backend: &'a mut S, transform: &Viewport) -> SwRenderer<'a> {
        if self.rasterizer.supports_path() {
            self.scratch
                .prepare_scanline(usize::from(transform.physical_size().0));
        }
        let tex = backend.framebuffer();
        let mut r = self.rasterizer.with_scratch(tex, &mut self.scratch);
        if !self.blitter.is_noop() {
            r = r.with_blitter(&mut self.blitter);
        }
        r.viewport = *transform;
        r
    }

    fn try_make<'a>(
        &'a mut self,
        backend: &'a mut S,
        transform: &Viewport,
    ) -> Result<SwRenderer<'a>, RenderError> {
        if self.rasterizer.supports_path() {
            self.scratch
                .prepare_scanline(usize::from(transform.physical_size().0));
        }
        let tex = backend.try_framebuffer()?;
        let mut r = self.rasterizer.with_scratch(tex, &mut self.scratch);
        if !self.blitter.is_noop() {
            r = r.with_blitter(&mut self.blitter);
        }
        r.viewport = *transform;
        Ok(r)
    }
}

impl<S: FramebufferAccess, B: PixelBlitter> RendererFactory<S> for SwRendererFactory<B> {
    fn supports_projective(&self) -> Option<bool> {
        Some(self.rasterizer.supports_projective())
    }

    fn supports_scroll_blit(&self) -> bool {
        true
    }

    fn supports_prev_frame_scroll_blit(&self, backend: &S) -> bool {
        backend.has_prev_framebuffer()
    }

    fn snap_pixels(&self) -> bool {
        self.rasterizer.quality().snap_pixels
    }

    fn mirror_buffers(
        &mut self,
        backend: &mut S,
        plan: &crate::ui::dirty::DirtyRegions,
        redraw: &[PhysicalRect],
        transform: &Viewport,
    ) -> Result<(), RenderError> {
        if backend.buffer_count() <= 1
            || backend.persistence() == BackbufferPersistence::DoubleBuffered
        {
            return Ok(());
        }
        {
            let mut bufs = backend.all_buffers();
            if let Some((active, inactives)) = bufs.split_first_mut() {
                // Shift before blit — reversing smears the dirty pixels.
                let scale = transform.scale();
                for shift in &plan.shifts {
                    let Some(area) = transform.physical_rect(shift.area) else {
                        continue;
                    };
                    let dx_phys = (shift.dx * scale).trunc_to_int();
                    let dy_phys = (shift.dy * scale).trunc_to_int();
                    for inact in inactives.iter_mut() {
                        crate::surface::mirror::texture_scroll_in_place(
                            inact, area, dx_phys, dy_phys,
                        )?;
                    }
                }
                let mut blitter_dirty = false;
                for &area in redraw {
                    for inact in inactives.iter_mut() {
                        let copied = if !self.blitter.is_noop() {
                            if let (Ok(active_px), Ok(mut inact_px)) =
                                (active.read_pixels(), inact.pixels_mut())
                            {
                                let bounds = PhysicalRect::from_size(
                                    active_px.width().min(inact_px.width()),
                                    active_px.height().min(inact_px.height()),
                                );
                                if let Some(clipped) = area.intersection(bounds) {
                                    self.blitter.copy_rect(
                                        &mut inact_px,
                                        (clipped.x(), clipped.y()),
                                        &active_px,
                                        clipped,
                                    )
                                } else {
                                    false
                                }
                            } else {
                                false
                            }
                        } else {
                            false
                        };
                        if copied {
                            blitter_dirty = true;
                        } else {
                            if blitter_dirty {
                                self.blitter.sync();
                                blitter_dirty = false;
                            }
                            crate::surface::mirror::blit_region(inact, active, area)?;
                        }
                    }
                }
                if blitter_dirty {
                    self.blitter.sync();
                }
            }
        }
        Ok(())
    }

    fn present_frame(
        &mut self,
        mut flush: ActiveFlush<'_, S>,
        viewport: &Viewport,
        plan: &crate::ui::dirty::DirtyRegions,
        physical: &[PhysicalRect],
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
    ) -> Result<PresentTimings, PresentError> {
        let mut apply_in_place_shifts = true;
        if plan.shifts_from_prev && !plan.shifts.is_empty() {
            let _render_span = crate::core::perf::is_enabled()
                .then(|| crate::core::perf::enter(paint.render_span_name()));
            let copy_res = (|| {
                let (mut dst_tex, prev_tex) = flush.backend_mut().try_framebuffer_with_prev()?;
                let prev_tex = prev_tex.ok_or(RenderError::BackendFailure)?;
                let scale = viewport.scale();
                let mut blitter_dirty = false;
                for sop in &plan.shifts {
                    let Some(area) = viewport.physical_rect(sop.area) else {
                        continue;
                    };
                    let dx_phys = (sop.dx * scale).trunc_to_int();
                    let dy_phys = (sop.dy * scale).trunc_to_int();
                    if crate::surface::mirror::texture_scroll_from_prev(
                        &mut dst_tex,
                        &prev_tex,
                        area,
                        dx_phys,
                        dy_phys,
                        &mut self.blitter,
                    )? {
                        blitter_dirty = true;
                    }
                }
                if blitter_dirty {
                    self.blitter.sync();
                }
                Ok::<(), RenderError>(())
            })();
            if let Err(error) = copy_res {
                if !self.blitter.is_noop() {
                    self.blitter.sync();
                }
                return Err(PresentError::render(error, sample_clock(clock_ns)));
            }
            apply_in_place_shifts = false;
        }
        let result = present_full_frame_with_shifts(
            self,
            flush,
            viewport,
            plan,
            physical,
            clock_ns,
            paint,
            apply_in_place_shifts,
        );
        if result.is_err() && !self.blitter.is_noop() {
            self.blitter.sync();
        }
        result
    }

    fn snapshot_frame<R>(
        &mut self,
        flush: ActiveFlush<'_, S>,
        viewport: &Viewport,
        plan: &crate::ui::dirty::DirtyRegions,
        area: PhysicalRect,
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
        readback: impl FnOnce(&mut dyn Renderer, &Viewport) -> Result<R, RenderError>,
    ) -> Result<(PresentTimings, Result<R, RenderError>), PresentError> {
        let result =
            snapshot_full_frame(self, flush, viewport, plan, area, clock_ns, paint, readback);
        if result.is_err() && !self.blitter.is_noop() {
            self.blitter.sync();
        }
        result
    }

    fn trim_memory(&mut self) {
        self.scratch.trim_memory();
    }
}

/// Default software renderer factory for [`BandAccess`] surfaces.
///
/// Retains reusable software path and clip scratch across frames, drives
/// strip-by-strip presentation through [`SwBandRenderer`], and supports an
/// optional inline [`PixelBlitter`] for hardware/SIMD strip fills and blits.
pub struct SwBandRendererFactory<B: PixelBlitter = NoopBlitter> {
    scratch: SwScratch,
    rasterizer: SwRasterizer,
    blitter: B,
}

impl SwBandRendererFactory {
    /// Select 2D affine software band rendering (omits 3D projection code).
    pub fn affine() -> Self {
        Self::from_rasterizer(SwRasterizer::AFFINE)
    }

    /// Select 3D projective software band rendering.
    pub fn projective() -> Self {
        Self::from_rasterizer(SwRasterizer::PROJECTIVE)
    }

    /// Construct a software band factory backed by an explicit [`SwRasterizer`].
    #[inline(always)]
    pub fn from_rasterizer(rasterizer: SwRasterizer) -> Self {
        Self {
            scratch: SwScratch::new(),
            rasterizer,
            blitter: NoopBlitter,
        }
    }

    /// Platform default band factory: [`Self::projective`] with `std`,
    /// [`Self::affine`] on `no_std`.
    pub fn platform_default() -> Self {
        #[cfg(feature = "std")]
        {
            Self::projective()
        }
        #[cfg(not(feature = "std"))]
        {
            Self::affine()
        }
    }
}

impl<B: PixelBlitter> SwBandRendererFactory<B> {
    /// Configure per-primitive software rasterization quality switches.
    pub fn with_quality(mut self, quality: SwQuality) -> Self {
        self.rasterizer = self.rasterizer.with_quality(quality);
        self
    }

    /// Configure a bounded, zero-fragmentation A8 coverage cache for rasterized
    /// axis-aligned SDF glyphs (`0` disables caching and allocates zero bytes).
    pub fn with_sdf_cache_bytes(mut self, bytes: usize) -> Self {
        self.scratch.configure_sdf_cache(bytes);
        self
    }

    /// Attach a 2D hardware or SIMD [`PixelBlitter`] inline with zero heap allocation.
    pub fn with_blitter<Next: PixelBlitter>(self, blitter: Next) -> SwBandRendererFactory<Next> {
        SwBandRendererFactory {
            scratch: self.scratch,
            rasterizer: self.rasterizer,
            blitter,
        }
    }

    /// Borrow the attached [`PixelBlitter`].
    #[inline]
    pub const fn blitter(&self) -> &B {
        &self.blitter
    }

    /// Mutably borrow the attached [`PixelBlitter`].
    #[inline]
    pub fn blitter_mut(&mut self) -> &mut B {
        &mut self.blitter
    }

    /// Active software rasterizer configuration.
    pub const fn rasterizer(&self) -> SwRasterizer {
        self.rasterizer
    }

    /// Active per-primitive software quality settings.
    pub const fn quality(&self) -> SwQuality {
        self.rasterizer.quality()
    }
}

impl Default for SwBandRendererFactory {
    fn default() -> Self {
        Self::platform_default()
    }
}

impl SoftwareFactory for SwBandRendererFactory {
    #[inline(always)]
    fn affine() -> Self {
        Self::affine()
    }

    #[inline(always)]
    fn projective() -> Self {
        Self::projective()
    }

    #[inline(always)]
    fn from_rasterizer(rasterizer: SwRasterizer) -> Self {
        Self::from_rasterizer(rasterizer)
    }

    #[inline(always)]
    fn rasterizer(&self) -> SwRasterizer {
        Self::rasterizer(self)
    }

    #[inline(always)]
    fn quality(&self) -> SwQuality {
        Self::quality(self)
    }

    #[inline(always)]
    fn with_quality(self, quality: SwQuality) -> Self {
        Self::with_quality(self, quality)
    }
}

impl<B: PixelBlitter> BandRendererMaker for SwBandRendererFactory<B> {
    type Renderer<'a>
        = SwBandRenderer<SwRenderer<'a>>
    where
        Self: 'a;

    fn prepare_band_frame(&mut self, viewport: &Viewport, band_capacity_pixels: usize) {
        if self.rasterizer.supports_path() {
            let max_strip_w = usize::from(viewport.physical_size().0).min(band_capacity_pixels);
            self.scratch.prepare_scanline(max_strip_w);
            self.scratch
                .set_clip_mask_reserve_hint(band_capacity_pixels);
        }
    }

    #[inline(always)]
    fn make_band<'a>(
        &'a mut self,
        pixels: &'a mut [u8],
        band_area: PhysicalRect,
        format: ColorFormat,
        viewport: &Viewport,
    ) -> Result<Self::Renderer<'a>, RenderError> {
        let tex = Texture::new(pixels, band_area.width(), band_area.height(), format)?;
        let mut sw = self
            .rasterizer
            .with_scratch(tex, &mut self.scratch)
            .with_target_origin((band_area.x(), band_area.y()));
        if !self.blitter.is_noop() {
            sw = sw.with_blitter(&mut self.blitter);
        }
        sw.viewport = *viewport;
        Ok(SwBandRenderer::new(sw, band_area, *viewport))
    }
}

impl<S: BandAccess, B: PixelBlitter> RendererFactory<S> for SwBandRendererFactory<B> {
    fn supports_projective(&self) -> Option<bool> {
        Some(self.rasterizer.supports_projective())
    }

    fn supports_scroll_blit(&self) -> bool {
        false
    }

    fn snap_pixels(&self) -> bool {
        self.rasterizer.quality().snap_pixels
    }

    fn supports_snapshot(&self) -> bool {
        false
    }

    fn present_frame(
        &mut self,
        flush: ActiveFlush<'_, S>,
        viewport: &Viewport,
        _plan: &crate::ui::dirty::DirtyRegions,
        physical: &[PhysicalRect],
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
    ) -> Result<PresentTimings, PresentError> {
        let result = present_band_frame(self, flush, viewport, physical, clock_ns, paint);
        if result.is_err() && !self.blitter.is_noop() {
            self.blitter.sync();
        }
        result
    }

    fn trim_memory(&mut self) {
        self.scratch.trim_memory();
    }
}

#[cfg(test)]
#[path = "../../tests/unit/render/factory.rs"]
mod tests;
