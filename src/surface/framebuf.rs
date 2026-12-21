use alloc::vec::Vec;
use core::fmt;

use super::{
    DisplayInfo, FramebufferAccess, HostCapabilities, InputEvent, RedrawStrategy, Surface,
    logical_from_physical,
};
use crate::render::RenderError;
use crate::render::factory::{DefaultRenderer, SwRendererFactory};
use crate::render::texture::{ColorFormat, Texture};
use crate::types::{Fixed, PhysicalRect};

/// Error returned when validating an externally provided framebuffer slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramebufError {
    /// The required byte length overflowed `usize`.
    SizeOverflow,
    /// The caller-provided buffer is smaller than `width * height * bytes_per_pixel`.
    BufferTooSmall { required: usize, actual: usize },
}

impl fmt::Display for FramebufError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::SizeOverflow => f.write_str("framebuffer byte size overflow"),
            Self::BufferTooSmall { required, actual } => {
                write!(
                    f,
                    "framebuffer too small: need at least {required} bytes, got {actual}"
                )
            }
        }
    }
}

impl core::error::Error for FramebufError {}

/// Zero-sized default input source that never emits events.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoInput;

/// Event source polled by [`FramebufSurface::poll_event`].
pub trait InputSource {
    fn poll(&mut self) -> Option<InputEvent>;
}

impl InputSource for NoInput {
    #[inline]
    fn poll(&mut self) -> Option<InputEvent> {
        None
    }
}

impl<F: FnMut() -> Option<InputEvent>> InputSource for F {
    #[inline]
    fn poll(&mut self) -> Option<InputEvent> {
        (self)()
    }
}

/// Flush callback invoked by [`FramebufSurface::flush`].
///
/// Any infallible `FnMut(&[u8], PhysicalRect)` implements this trait directly.
/// Wrap fallible callbacks with [`FallibleFlush`] or use
/// [`FramebufSurfaceBuilder::try_flush`].
pub trait FlushHandler {
    fn flush(&mut self, buf: &[u8], area: PhysicalRect) -> Result<(), RenderError>;
}

impl<F: FnMut(&[u8], PhysicalRect)> FlushHandler for F {
    #[inline]
    fn flush(&mut self, buf: &[u8], area: PhysicalRect) -> Result<(), RenderError> {
        (self)(buf, area);
        Ok(())
    }
}

/// Adapter that turns a fallible flush closure into a [`FlushHandler`].
#[derive(Clone, Copy, Debug)]
pub struct FallibleFlush<F>(pub F);

impl<F: FnMut(&[u8], PhysicalRect) -> Result<(), RenderError>> FlushHandler for FallibleFlush<F> {
    #[inline]
    fn flush(&mut self, buf: &[u8], area: PhysicalRect) -> Result<(), RenderError> {
        (self.0)(buf, area)
    }
}

fn required_bytes(width: u16, height: u16, format: ColorFormat) -> Result<usize, FramebufError> {
    usize::from(width)
        .checked_mul(usize::from(height))
        .and_then(|px| px.checked_mul(format.bytes_per_pixel()))
        .ok_or(FramebufError::SizeOverflow)
}

fn normalize_scale(scale: Fixed) -> Fixed {
    if scale <= Fixed::ZERO {
        Fixed::ONE
    } else {
        scale
    }
}

/// Marker indicating [`FramebufSurfaceBuilder`] will allocate an owned `Vec<u8>` buffer.
#[doc(hidden)]
pub struct OwnedStorage;

/// Chainable builder for [`FramebufSurface`].
///
/// - Created via [`FramebufSurface::builder`] for a heap-owned `Vec<u8>` buffer
///   (infallible `.build()`).
/// - Created via [`FramebufSurface::from_buffer`] for a caller-owned static/DMA
///   buffer (zero heap allocations, fallible `.build() -> Result<_, FramebufError>`).
#[must_use = "call build() to construct the FramebufSurface"]
pub struct FramebufSurfaceBuilder<F, I = NoInput, S = OwnedStorage> {
    storage: S,
    width: u16,
    height: u16,
    scale: Fixed,
    format: ColorFormat,
    redraw_strategy: RedrawStrategy,
    headless: bool,
    flush: F,
    input: I,
}

impl<F, I, S> FramebufSurfaceBuilder<F, I, S> {
    /// Set the physical pixel format (defaults to [`ColorFormat::RGBA8888`] on
    /// [`FramebufSurface::builder`]).
    pub fn format(mut self, format: ColorFormat) -> Self {
        self.format = format;
        self
    }

    /// Set the HiDPI scale factor. `width` / `height` remain the **physical**
    /// framebuffer dimensions; logical dimensions reported by `display_info()`
    /// become `(physical / scale)`.
    pub fn scale(mut self, scale: Fixed) -> Self {
        self.scale = scale;
        self
    }

    /// Select how dirty regions are grouped before painting.
    pub fn redraw_strategy(mut self, strategy: RedrawStrategy) -> Self {
        self.redraw_strategy = strategy;
        self
    }

    /// Mark whether this surface runs without a live user-facing display (`HostCapabilities.headless`).
    pub const fn headless(mut self, headless: bool) -> Self {
        self.headless = headless;
        self
    }

    /// Attach an input polling callback or [`InputSource`].
    pub fn input<J: InputSource>(self, input: J) -> FramebufSurfaceBuilder<F, J, S> {
        FramebufSurfaceBuilder {
            storage: self.storage,
            width: self.width,
            height: self.height,
            scale: self.scale,
            format: self.format,
            redraw_strategy: self.redraw_strategy,
            headless: self.headless,
            flush: self.flush,
            input,
        }
    }

    /// Replace the flush callback with a fallible handler returning
    /// `Result<(), RenderError>`.
    pub fn try_flush<G>(self, flush: G) -> FramebufSurfaceBuilder<FallibleFlush<G>, I, S>
    where
        G: FnMut(&[u8], PhysicalRect) -> Result<(), RenderError>,
    {
        FramebufSurfaceBuilder {
            storage: self.storage,
            width: self.width,
            height: self.height,
            scale: self.scale,
            format: self.format,
            redraw_strategy: self.redraw_strategy,
            headless: self.headless,
            flush: FallibleFlush(flush),
            input: self.input,
        }
    }
}

impl<F: FlushHandler, I: InputSource> FramebufSurfaceBuilder<F, I, OwnedStorage> {
    /// Allocate the owned `Vec<u8>` backing buffer and construct the surface.
    pub fn build(self) -> FramebufSurface<F, I, Vec<u8>> {
        let len = required_bytes(self.width, self.height, self.format)
            .expect("framebuffer dimensions exceed addressable memory");
        let buf = alloc::vec![0u8; len];
        FramebufSurface {
            buf,
            width: self.width,
            height: self.height,
            scale: normalize_scale(self.scale),
            format: self.format,
            redraw_strategy: self.redraw_strategy,
            headless: self.headless,
            flush_cb: self.flush,
            input: self.input,
        }
    }
}

impl<F: FlushHandler, I: InputSource, S: AsRef<[u8]> + AsMut<[u8]>>
    FramebufSurfaceBuilder<F, I, S>
{
    /// Validate that the borrowed/external buffer is large enough and construct
    /// the surface without heap allocation.
    pub fn build(self) -> Result<FramebufSurface<F, I, S>, FramebufError> {
        let required = required_bytes(self.width, self.height, self.format)?;
        let actual = self.storage.as_ref().len();
        if actual < required {
            return Err(FramebufError::BufferTooSmall { required, actual });
        }
        Ok(FramebufSurface {
            buf: self.storage,
            width: self.width,
            height: self.height,
            scale: normalize_scale(self.scale),
            format: self.format,
            redraw_strategy: self.redraw_strategy,
            headless: self.headless,
            flush_cb: self.flush,
            input: self.input,
        })
    }
}

/// CPU-accessible framebuffer surface with pluggable storage (`Vec<u8>` by
/// default, or any `&mut [u8]` / `[u8; N]` / `Box<[u8]>` via
/// [`FramebufSurface::from_buffer`]), flush callback, and optional input source.
///
/// `width` / `height` are the **physical** framebuffer dimensions; HiDPI is
/// opt-in via [`FramebufSurfaceBuilder::scale`].
pub struct FramebufSurface<F, I = NoInput, S = Vec<u8>> {
    buf: S,
    width: u16,
    height: u16,
    scale: Fixed,
    format: ColorFormat,
    redraw_strategy: RedrawStrategy,
    headless: bool,
    flush_cb: F,
    input: I,
}

impl FramebufSurface<fn(&[u8], PhysicalRect)> {
    /// In-memory RGBA8888 framebuffer without a display callback or external events.
    pub fn headless(width: u16, height: u16) -> Self {
        Self::builder(width, height, (|_, _| {}) as fn(&[u8], PhysicalRect))
            .headless(true)
            .build()
    }
}

impl<F: FnMut(&[u8], PhysicalRect)> FramebufSurface<F> {
    /// Quick constructor for an owned RGBA8888 framebuffer at scale 1.0.
    pub fn new(physical_w: u16, physical_h: u16, flush_cb: F) -> Self {
        Self::builder(physical_w, physical_h, flush_cb).build()
    }

    /// Start configuring an owned `Vec<u8>` framebuffer surface.
    pub fn builder(physical_w: u16, physical_h: u16, flush_cb: F) -> FramebufSurfaceBuilder<F> {
        FramebufSurfaceBuilder {
            storage: OwnedStorage,
            width: physical_w,
            height: physical_h,
            scale: Fixed::ONE,
            format: ColorFormat::RGBA8888,
            redraw_strategy: RedrawStrategy::Adaptive,
            headless: false,
            flush: flush_cb,
            input: NoInput,
        }
    }

    /// Start configuring a zero-heap framebuffer backed by caller-owned storage
    /// (such as a static DMA slice `&'a mut [u8]` or inline `[u8; N]`).
    pub fn from_buffer<S: AsRef<[u8]> + AsMut<[u8]>>(
        storage: S,
        physical_w: u16,
        physical_h: u16,
        format: ColorFormat,
        flush_cb: F,
    ) -> FramebufSurfaceBuilder<F, NoInput, S> {
        FramebufSurfaceBuilder {
            storage,
            width: physical_w,
            height: physical_h,
            scale: Fixed::ONE,
            format,
            redraw_strategy: RedrawStrategy::Adaptive,
            headless: false,
            flush: flush_cb,
            input: NoInput,
        }
    }
}

impl<F, I> FramebufSurface<F, I, Vec<u8>> {
    /// Resize the owned physical backing framebuffer. No-op when dimensions match.
    pub fn resize(&mut self, physical_w: u16, physical_h: u16) {
        if self.width == physical_w && self.height == physical_h {
            return;
        }
        let len = required_bytes(physical_w, physical_h, self.format)
            .expect("framebuffer dimensions exceed addressable memory");
        self.buf.clear();
        self.buf.resize(len, 0);
        self.width = physical_w;
        self.height = physical_h;
    }
}

impl<F, I, S: AsRef<[u8]>> FramebufSurface<F, I, S> {
    /// Borrow the active physical pixel bytes (`width * height * bytes_per_pixel`).
    pub fn pixels(&self) -> &[u8] {
        let len =
            usize::from(self.width) * usize::from(self.height) * self.format.bytes_per_pixel();
        &self.buf.as_ref()[..len]
    }
}

impl<F: FlushHandler, I: InputSource, S: AsRef<[u8]> + AsMut<[u8]>> DefaultRenderer
    for FramebufSurface<F, I, S>
{
    type Factory = SwRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        SwRendererFactory::platform_default()
    }
}

impl<F: FlushHandler, I: InputSource, S: AsRef<[u8]> + AsMut<[u8]>> Surface
    for FramebufSurface<F, I, S>
{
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

    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        let len =
            usize::from(self.width) * usize::from(self.height) * self.format.bytes_per_pixel();
        self.flush_cb.flush(&self.buf.as_ref()[..len], area)
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.input.poll()
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        self.redraw_strategy
    }

    fn host_capabilities(&self) -> HostCapabilities {
        HostCapabilities {
            headless: self.headless,
            ..HostCapabilities::default()
        }
    }
}

impl<F: FlushHandler, I: InputSource, S: AsRef<[u8]> + AsMut<[u8]>> FramebufferAccess
    for FramebufSurface<F, I, S>
{
    fn framebuffer(&mut self) -> Texture<'_> {
        let len =
            usize::from(self.width) * usize::from(self.height) * self.format.bytes_per_pixel();
        Texture::new(
            &mut self.buf.as_mut()[..len],
            self.width,
            self.height,
            self.format,
        )
        .expect("valid pixel storage")
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/framebuf.rs"]
mod tests;
