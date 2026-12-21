use alloc::vec::Vec;

use super::{
    DisplayInfo, FramebufferAccess, InputEvent, RedrawStrategy, Surface, logical_from_physical,
};
use crate::render::texture::{ColorFormat, Texture};
use crate::types::{Fixed, PhysicalRect};

/// Owns a physical-pixel-sized byte buffer and calls the user flush
/// callback each frame. `width` / `height` are the **physical**
/// framebuffer size; HiDPI is opt-in via `with_scale`.
pub struct FramebufSurface<F: FnMut(&[u8], PhysicalRect)> {
    buf: Vec<u8>,
    width: u16,
    height: u16,
    scale: Fixed,
    format: ColorFormat,
    redraw_strategy: RedrawStrategy,
    flush_cb: F,
}

impl FramebufSurface<fn(&[u8], PhysicalRect)> {
    /// In-memory framebuffer without a display callback or external events.
    pub fn headless(width: u16, height: u16) -> Self {
        Self::new(width, height, |_, _| {})
    }
}

impl<F: FnMut(&[u8], PhysicalRect)> FramebufSurface<F> {
    pub fn new(width: u16, height: u16, flush_cb: F) -> Self {
        Self::with_scale_and_format(width, height, Fixed::ONE, ColorFormat::RGBA8888, flush_cb)
    }

    pub fn with_format(width: u16, height: u16, format: ColorFormat, flush_cb: F) -> Self {
        Self::with_scale_and_format(width, height, Fixed::ONE, format, flush_cb)
    }

    /// Construct a backend that renders into a `physical_w × physical_h`
    /// byte buffer but reports `(physical / scale)` as the logical
    /// screen size — user code then writes its layout against the
    /// logical dims and the scale is applied by the render pipeline.
    pub fn with_scale(physical_w: u16, physical_h: u16, scale: Fixed, flush_cb: F) -> Self {
        Self::with_scale_and_format(
            physical_w,
            physical_h,
            scale,
            ColorFormat::RGBA8888,
            flush_cb,
        )
    }

    pub fn with_scale_and_format(
        physical_w: u16,
        physical_h: u16,
        scale: Fixed,
        format: ColorFormat,
        flush_cb: F,
    ) -> Self {
        let scale = if scale <= Fixed::ZERO {
            Fixed::ONE
        } else {
            scale
        };
        let buf =
            alloc::vec![0u8; physical_w as usize * physical_h as usize * format.bytes_per_pixel()];
        Self {
            buf,
            width: physical_w,
            height: physical_h,
            scale,
            format,
            redraw_strategy: RedrawStrategy::Adaptive,
            flush_cb,
        }
    }

    /// Select how dirty regions are grouped before painting.
    pub fn with_redraw_strategy(mut self, strategy: RedrawStrategy) -> Self {
        self.redraw_strategy = strategy;
        self
    }

    /// Resize the physical backing framebuffer. No-op when dimensions match.
    pub fn resize(&mut self, physical_w: u16, physical_h: u16) {
        if self.width == physical_w && self.height == physical_h {
            return;
        }
        let len = physical_w as usize * physical_h as usize * self.format.bytes_per_pixel();
        self.buf.clear();
        self.buf.resize(len, 0);
        self.width = physical_w;
        self.height = physical_h;
    }
}

impl<F: FnMut(&[u8], PhysicalRect)> crate::render::factory::DefaultRenderer for FramebufSurface<F> {
    type Factory = crate::render::factory::SwRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        crate::render::factory::SwRendererFactory::platform_default()
    }
}

impl<F: FnMut(&[u8], PhysicalRect)> Surface for FramebufSurface<F> {
    fn display_info(&self) -> DisplayInfo {
        let (lw, lh) = logical_from_physical(self.width, self.height, self.scale);
        DisplayInfo {
            width: lw,
            height: lh,
            scale: self.scale,
            format: self.format,
        }
    }

    fn physical_size(&self) -> (u32, u32) {
        (self.width as u32, self.height as u32)
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), crate::render::RenderError> {
        (self.flush_cb)(&self.buf, area);
        Ok(())
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        None
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        self.redraw_strategy
    }
}

impl<F: FnMut(&[u8], PhysicalRect)> FramebufferAccess for FramebufSurface<F> {
    fn framebuffer(&mut self) -> Texture<'_> {
        Texture::new(&mut self.buf, self.width, self.height, self.format)
            .expect("valid pixel storage")
    }
}
