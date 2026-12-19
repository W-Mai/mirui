//! `softbuffer`-backed desktop presenter for non-macOS targets (Windows Win32
//! `CreateDIBSection` + `BitBlt`, Linux Wayland `wl_shm`, Linux X11 MIT-SHM,
//! and KMS/DRM).
//!
//! Pairs [`DamageHistory`] with [`pack_rgba8888_rect_to_bgra_strided`] so
//! single-, double-, triple-, and quad-buffered swapchains all repack strictly
//! `O(damage)` pixels and submit only `cur_damage` to `present_with_damage`.

use alloc::string::ToString;
use alloc::sync::Arc;
use core::num::NonZeroU32;

use winit::window::Window;

use super::SoftbufferError;
use super::presenter::{
    DAMAGE_RECT_CAPACITY, DamageHistory, DamageRects, DesktopPresenter,
    pack_rgba8888_rect_to_bgra_strided,
};
use crate::render::RenderError;
use crate::types::PhysicalRect;

/// Track up to 4 prior frames of damage (covers buffer ages `1..=5`).
const DAMAGE_HISTORY_DEPTH: usize = 4;

pub(super) struct SoftbufferCratePresenter {
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    surface_w: u32,
    surface_h: u32,
    history: DamageHistory<DAMAGE_HISTORY_DEPTH>,
}

impl SoftbufferCratePresenter {
    fn ensure_surface_size(&mut self, phys_w: u16, phys_h: u16) -> Result<(), RenderError> {
        let width = u32::from(phys_w);
        let height = u32::from(phys_h);
        let Some(nz_w) = NonZeroU32::new(width) else {
            return Err(RenderError::SurfaceUnavailable);
        };
        let Some(nz_h) = NonZeroU32::new(height) else {
            return Err(RenderError::SurfaceUnavailable);
        };
        if self.surface_w != width || self.surface_h != height {
            self.surface
                .resize(nz_w, nz_h)
                .map_err(|_| RenderError::BackendFailure)?;
            self.surface_w = width;
            self.surface_h = height;
            self.history.reset();
        }
        Ok(())
    }
}

impl DesktopPresenter for SoftbufferCratePresenter {
    fn new(window: &Arc<Window>) -> Result<Self, SoftbufferError> {
        let context = softbuffer::Context::new(window.clone())
            .map_err(|err| SoftbufferError::Surface(err.to_string()))?;
        let surface = softbuffer::Surface::new(&context, window.clone())
            .map_err(|err| SoftbufferError::Surface(err.to_string()))?;
        Ok(Self {
            surface,
            surface_w: 0,
            surface_h: 0,
            history: DamageHistory::new(),
        })
    }

    fn present(
        &mut self,
        src_rgba: &[u8],
        phys_w: u16,
        phys_h: u16,
        cur_damage: &DamageRects<DAMAGE_RECT_CAPACITY>,
    ) -> Result<(), RenderError> {
        self.ensure_surface_size(phys_w, phys_h)?;
        let full = PhysicalRect::from_size(phys_w, phys_h);

        let mut buffer = self
            .surface
            .buffer_mut()
            .map_err(|_| RenderError::BackendFailure)?;
        let pack_rects = self.history.pack_rects(buffer.age(), cur_damage, full);

        let stride_px = usize::from(phys_w);
        for &rect in pack_rects.as_slice() {
            if !pack_rgba8888_rect_to_bgra_strided::<false>(
                src_rgba,
                stride_px,
                &mut buffer,
                stride_px,
                rect,
            ) {
                return Err(RenderError::BackendFailure);
            }
        }

        let mut sb_rects = [softbuffer::Rect {
            x: 0,
            y: 0,
            width: NonZeroU32::MIN,
            height: NonZeroU32::MIN,
        }; DAMAGE_RECT_CAPACITY];
        let mut sb_len = 0usize;
        for &rect in cur_damage.as_slice() {
            if let (Some(dw), Some(dh)) = (
                NonZeroU32::new(u32::from(rect.width())),
                NonZeroU32::new(u32::from(rect.height())),
            ) {
                sb_rects[sb_len] = softbuffer::Rect {
                    x: u32::from(rect.x()),
                    y: u32::from(rect.y()),
                    width: dw,
                    height: dh,
                };
                sb_len += 1;
            }
        }
        if sb_len > 0 {
            buffer
                .present_with_damage(&sb_rects[..sb_len])
                .map_err(|_| RenderError::BackendFailure)?;
        } else {
            buffer.present().map_err(|_| RenderError::BackendFailure)?;
        }

        self.history.record_presented(cur_damage);
        Ok(())
    }
}
