use super::backends::sw::SwScratch;
use super::canvas::Canvas;
use super::projective_fallback::ProjectiveFallback;
use super::renderer::{RenderError, Renderer};
use super::{SwQuality, SwRasterizer, SwRenderer};
use crate::surface::{FramebufferAccess, Surface};
use crate::types::Viewport;

/// Builds a Renderer each frame, given mutable access to the backend and
/// the current logical/physical coord transform.
///
/// The factory is parameterised over the backend type so each GPU backend
/// can bind to its own concrete `B` and reach into backend-specific
/// resources (SDL canvas, wgpu device, VG-Lite context). CPU-raster
/// factories (like [`SwRendererFactory`]) use the [`FramebufferAccess`]
/// sub-trait bound to obtain a `Texture<'_>` from any compatible backend.
pub trait RendererFactory<B: Surface> {
    type Renderer<'a>: Renderer + Canvas
    where
        Self: 'a,
        B: 'a;
    fn make<'a>(&'a mut self, backend: &'a mut B, transform: &Viewport) -> Self::Renderer<'a>;

    /// Whether this factory enables projective drawing. A custom backend
    /// can leave this unknown when support varies per target or command.
    fn supports_projective(&self) -> Option<bool> {
        None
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
        _redraw: &[crate::types::PhysicalRect],
        _transform: &Viewport,
    ) -> Result<(), RenderError> {
        Ok(())
    }

    /// Releases reconstructible renderer caches after a platform memory warning.
    fn trim_memory(&mut self) {}

    /// Optional cache inspection hook. Factories without internal caches leave this empty.
    fn visit_caches(
        &self,
        _visit: &mut dyn FnMut(&'static str, &dyn crate::core::cache::CacheInspect),
    ) {
    }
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
/// for any backend exposing a CPU framebuffer.
pub struct SwRendererFactory {
    scratch: SwScratch,
    rasterizer: SwRasterizer,
}

impl SwRendererFactory {
    /// Select software rendering without 3D perspective projection. Rotations,
    /// translations, scales and explicit quads remain available, while 3D
    /// projection code can be dead-code eliminated on small targets.
    pub fn affine() -> Self {
        Self {
            scratch: SwScratch::new(),
            rasterizer: SwRasterizer::AFFINE,
        }
    }

    /// Select software rendering with 3D perspective projection support.
    pub fn projective() -> Self {
        Self {
            scratch: SwScratch::new(),
            rasterizer: SwRasterizer::PROJECTIVE,
        }
    }

    /// Configure per-primitive software rasterization quality switches.
    pub fn with_quality(mut self, quality: SwQuality) -> Self {
        self.rasterizer = self.rasterizer.with_quality(quality);
        self
    }

    /// Active software rasterizer configuration.
    pub const fn rasterizer(&self) -> SwRasterizer {
        self.rasterizer
    }

    /// Active per-primitive software quality settings.
    pub const fn quality(&self) -> SwQuality {
        self.rasterizer.quality()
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

impl Default for SwRendererFactory {
    fn default() -> Self {
        Self::platform_default()
    }
}

impl<B: FramebufferAccess> RendererFactory<B> for SwRendererFactory {
    type Renderer<'a>
        = SwRenderer<'a>
    where
        Self: 'a,
        B: 'a;
    fn make<'a>(&'a mut self, backend: &'a mut B, transform: &Viewport) -> SwRenderer<'a> {
        self.scratch
            .prepare_scanline(usize::from(transform.physical_size().0));
        let tex = backend.framebuffer();
        let mut r = self.rasterizer.with_scratch(tex, &mut self.scratch);
        r.viewport = *transform;
        r
    }

    fn supports_projective(&self) -> Option<bool> {
        Some(self.rasterizer.supports_projective())
    }

    fn mirror_buffers(
        &mut self,
        backend: &mut B,
        plan: &crate::ui::dirty::DirtyRegions,
        redraw: &[crate::types::PhysicalRect],
        transform: &Viewport,
    ) -> Result<(), RenderError> {
        if backend.buffer_count() <= 1 {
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
                for &area in redraw {
                    for inact in inactives.iter_mut() {
                        crate::surface::mirror::blit_region(inact, active, area)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn trim_memory(&mut self) {
        self.scratch = SwScratch::new();
    }
}

#[cfg(test)]
#[path = "../../tests/unit/render/factory.rs"]
mod tests;
