use crate::render::texture::{AlphaMode, TexturePixels, TexturePixelsMut};
use crate::types::{Color, PhysicalRect};

/// Optional 2D pixel blitter accelerated by on-chip DMA2D / PPA / PXP / SIMD
/// hardware, attached to [`crate::render::SwRendererFactory`] or
/// [`crate::render::SwBandRendererFactory`].
///
/// All coordinates passed to trait methods are already transformed, snapped
/// (when `SwQuality::snap_pixels` is enabled), clipped to both viewport and
/// target bounds, and expressed in target-local physical pixels
/// (`0..dst.width()`, `0..dst.height()`). Calls are only issued when no
/// arbitrary path `clip_mask` is active.
///
/// Each operation returns `true` when completed (or queued) by the blitter,
/// or `false` to fall back transparently to `SwRenderer` CPU rasterization.
pub trait PixelBlitter {
    /// Fill an axis-aligned physical rectangle in `dst`.
    ///
    /// `color.a` already incorporates the draw's effective opacity (`0..=255`).
    /// Implementations targeting opaque framebuffers should verify
    /// `dst.alpha_mode() == AlphaMode::Opaque` (or handle destination-alpha
    /// accumulation when `AlphaMode::Blend` is active).
    fn fill_rect(
        &mut self,
        _dst: &mut TexturePixelsMut<'_>,
        _rect: PhysicalRect,
        _color: Color,
    ) -> bool {
        false
    }

    /// Copy `src_rect` from `src` into `dst` at `dst_origin` without alpha
    /// blending (pixel-format conversion optional). Used for opaque 1:1 blits
    /// and ping-pong `mirror_buffers` dirty-region copies.
    fn copy_rect(
        &mut self,
        _dst: &mut TexturePixelsMut<'_>,
        _dst_origin: (u16, u16),
        _src: &TexturePixels<'_>,
        _src_rect: PhysicalRect,
    ) -> bool {
        false
    }

    /// Source-over composite `src_rect` from `src` onto `dst` at `dst_origin`
    /// with uniform `opa` (`1..=255`). `alpha_mode` distinguishes opaque
    /// sources from straight-alpha blended sources.
    fn blend_blit(
        &mut self,
        _dst: &mut TexturePixelsMut<'_>,
        _dst_origin: (u16, u16),
        _src: &TexturePixels<'_>,
        _src_rect: PhysicalRect,
        _opa: u8,
        _alpha_mode: AlphaMode,
    ) -> bool {
        false
    }

    /// Axis-aligned scaled blit from `src_rect` into `dst_rect` with uniform
    /// `opa` (`1..=255`) and source `alpha_mode` (e.g. ESP32 PPA SRM, NXP PXP).
    fn scale_blit(
        &mut self,
        _dst: &mut TexturePixelsMut<'_>,
        _dst_rect: PhysicalRect,
        _src: &TexturePixels<'_>,
        _src_rect: PhysicalRect,
        _opa: u8,
        _alpha_mode: AlphaMode,
    ) -> bool {
        false
    }

    /// Wait for any in-flight asynchronous DMA writes to finish and ensure
    /// CPU cache coherence before software fallback reads/writes `dst` or
    /// before display flush.
    fn sync(&mut self) {}

    /// Internal marker allowing `SwRendererFactory<NoopBlitter>` to omit
    /// `dyn PixelBlitter` vtable creation completely.
    #[doc(hidden)]
    #[inline(always)]
    fn is_noop(&self) -> bool
    where
        Self: Sized,
    {
        false
    }
}

/// Zero-sized no-op blitter used as the default generic parameter on
/// [`crate::render::SwRendererFactory`] and [`crate::render::SwBandRendererFactory`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NoopBlitter;

impl PixelBlitter for NoopBlitter {
    #[inline(always)]
    fn is_noop(&self) -> bool {
        true
    }
}

pub(super) struct SwBlitterState<'a> {
    blitter: Option<&'a mut dyn PixelBlitter>,
    dirty: bool,
    last_solid_fill: Option<(PhysicalRect, Color)>,
}

impl<'a> SwBlitterState<'a> {
    #[inline(always)]
    pub(super) const fn empty() -> Self {
        Self {
            blitter: None,
            dirty: false,
            last_solid_fill: None,
        }
    }

    #[inline(always)]
    pub(super) fn set_blitter(&mut self, blitter: &'a mut dyn PixelBlitter) {
        self.sync();
        self.blitter = Some(blitter);
    }

    #[inline(always)]
    pub(super) fn has_blitter(&self) -> bool {
        self.blitter.is_some()
    }

    #[inline(always)]
    pub(super) fn sync(&mut self) {
        if self.dirty {
            if let Some(blitter) = self.blitter.as_deref_mut() {
                blitter.sync();
            }
            self.dirty = false;
        }
    }

    #[inline(always)]
    pub(super) fn invalidate_solid_fill(&mut self) {
        self.last_solid_fill = None;
    }

    #[inline(always)]
    pub(super) fn prepare_cpu_write(&mut self) {
        self.last_solid_fill = None;
        self.sync();
    }

    /// Returns `true` if `rect` is fully contained inside the previous opaque
    /// solid fill of the exact same `color` with no intervening draws.
    #[inline]
    pub(super) fn is_redundant_solid_fill(&self, rect: PhysicalRect, color: Color) -> bool {
        if let Some((prev_rect, prev_color)) = self.last_solid_fill {
            prev_color == color && prev_rect.intersection(rect) == Some(rect)
        } else {
            false
        }
    }

    #[inline]
    pub(super) fn record_solid_fill(&mut self, rect: PhysicalRect, color: Color) {
        self.last_solid_fill = Some((rect, color));
    }

    #[inline]
    pub(super) fn try_fill_rect(
        &mut self,
        dst: &mut TexturePixelsMut<'_>,
        rect: PhysicalRect,
        color: Color,
    ) -> bool {
        let Some(blitter) = self.blitter.as_deref_mut() else {
            return false;
        };
        if blitter.fill_rect(dst, rect, color) {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    #[inline]
    pub(super) fn try_copy_rect(
        &mut self,
        dst: &mut TexturePixelsMut<'_>,
        dst_origin: (u16, u16),
        src: &TexturePixels<'_>,
        src_rect: PhysicalRect,
    ) -> bool {
        let Some(blitter) = self.blitter.as_deref_mut() else {
            return false;
        };
        if blitter.copy_rect(dst, dst_origin, src, src_rect) {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    #[inline]
    pub(super) fn try_blend_blit(
        &mut self,
        dst: &mut TexturePixelsMut<'_>,
        dst_origin: (u16, u16),
        src: &TexturePixels<'_>,
        src_rect: PhysicalRect,
        opa: u8,
        alpha_mode: AlphaMode,
    ) -> bool {
        let Some(blitter) = self.blitter.as_deref_mut() else {
            return false;
        };
        if blitter.blend_blit(dst, dst_origin, src, src_rect, opa, alpha_mode) {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    #[inline]
    pub(super) fn try_scale_blit(
        &mut self,
        dst: &mut TexturePixelsMut<'_>,
        dst_rect: PhysicalRect,
        src: &TexturePixels<'_>,
        src_rect: PhysicalRect,
        opa: u8,
        alpha_mode: AlphaMode,
    ) -> bool {
        let Some(blitter) = self.blitter.as_deref_mut() else {
            return false;
        };
        if blitter.scale_blit(dst, dst_rect, src, src_rect, opa, alpha_mode) {
            self.dirty = true;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/blitter.rs"]
mod tests;
