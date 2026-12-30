use alloc::vec::Vec;
use core::fmt;

use super::transport::{PixelTransport, TransferFrame, TransportRing};
use super::{
    BackbufferPersistence, DisplayInfo, DisplayRotation, FramebufferAccess, HostCapabilities,
    InputEvent, RedrawStrategy, SafeAreaInsets, Surface, SurfaceMeta, logical_from_physical,
};
use crate::render::RenderError;
use crate::render::factory::{DefaultRenderer, SwRendererFactory};
use crate::render::texture::{ColorFormat, Texture};
use crate::types::{Fixed, PhysicalRect};

/// Error returned when validating an externally provided pixel buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramebufError {
    /// One or both physical display dimensions are zero.
    ZeroDimensions,
    /// The required byte length overflowed `usize`.
    SizeOverflow,
    /// The caller-provided buffer is smaller than the minimum required byte length.
    BufferTooSmall { required: usize, actual: usize },
}

impl fmt::Display for FramebufError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ZeroDimensions => f.write_str("framebuffer dimensions must be non-zero"),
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

/// Event source polled by [`FramebufSurface::poll_event`] and
/// [`super::band::BandSurface::poll_event`].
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

/// Synchronous flush callback invoked by [`FramebufSurface::flush`] and
/// [`super::band::BandSurface::single`].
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

/// Marker indicating [`FramebufSurfaceBuilder`] will allocate an owned `Vec<u8>` buffer.
#[doc(hidden)]
pub struct OwnedStorage;

/// Zero-sized flush marker for surfaces backed by a [`PixelTransport`].
#[doc(hidden)]
pub struct TransportFlush;

/// Internal DMA ring storage backing an asynchronous [`FramebufSurface`].
#[doc(hidden)]
pub struct DmaSlots<B, T: PixelTransport<B>, const N: usize> {
    ring: TransportRing<B, T, N>,
    drawing_slot: usize,
    submitted_current: bool,
    has_submitted_any: bool,
    pending_regions: [PhysicalRect; 16],
    pending_len: usize,
    needs_redraw: bool,
    deferred_error: Option<RenderError>,
}

impl<B, T: PixelTransport<B>, const N: usize> DmaSlots<B, T, N> {
    fn new(bufs: [B; N], transport: T) -> Self {
        Self {
            ring: TransportRing::new(bufs, transport),
            drawing_slot: 0,
            submitted_current: false,
            has_submitted_any: false,
            pending_regions: [PhysicalRect::EMPTY; 16],
            pending_len: 0,
            needs_redraw: false,
            deferred_error: None,
        }
    }

    #[inline]
    fn invalidate(&mut self) {
        self.needs_redraw = true;
        self.has_submitted_any = false;
    }
}

/// Chainable builder for [`FramebufSurface`].
///
/// - Created via [`FramebufSurface::builder`] for a heap-owned `Vec<u8>` buffer
///   (infallible `.build()`).
/// - Created via [`FramebufSurface::from_buffer`] for caller-owned storage
///   (zero heap allocations, fallible `.build() -> Result<_, FramebufError>`).
/// - Created via [`FramebufSurface::with_transport`] or
///   [`FramebufSurface::ping_pong`] for zero-copy ownership-transferring DMA or
///   scanout transports.
#[must_use = "call build() to construct the FramebufSurface"]
pub struct FramebufSurfaceBuilder<F, I = NoInput, S = OwnedStorage> {
    storage: S,
    meta: SurfaceMeta,
    safe_area: Option<SafeAreaInsets>,
    screen_radius: Fixed,
    screen_insets: SafeAreaInsets,
    rotation: DisplayRotation,
    flush: F,
    input: I,
}

impl<F, I, S> FramebufSurfaceBuilder<F, I, S> {
    /// Set the physical pixel format (defaults to [`ColorFormat::RGBA8888`] on
    /// [`FramebufSurface::builder`]).
    pub fn format(mut self, format: ColorFormat) -> Self {
        self.meta.format = format;
        self
    }

    /// Set the HiDPI scale factor. `width` / `height` remain the **physical**
    /// framebuffer dimensions; logical dimensions reported by `display_info()`
    /// become `(physical / scale)`.
    pub fn scale(mut self, scale: Fixed) -> Self {
        self.meta.scale = scale;
        self
    }

    /// Select how dirty regions are grouped before painting.
    pub fn redraw_strategy(mut self, strategy: RedrawStrategy) -> Self {
        self.meta.redraw_strategy = strategy;
        self
    }

    /// Mark whether this surface runs without a live user-facing display (`HostCapabilities.headless`).
    pub const fn headless(mut self, headless: bool) -> Self {
        self.meta.headless = headless;
        self
    }

    /// Explicitly override logical safe-area insets (for notches, status bars, or custom
    /// optical bezel margins). When omitted, [`Surface::safe_area_insets`] automatically
    /// derives the maximum-area inscribed rectangle from [`Self::screen_radius`].
    pub const fn safe_area_insets(mut self, insets: SafeAreaInsets) -> Self {
        self.safe_area = Some(insets);
        self
    }

    /// Declare the physical display corner radius in logical pixels (for concentric UI corners).
    pub const fn screen_radius(mut self, radius: Fixed) -> Self {
        self.screen_radius = radius;
        self
    }

    /// Declare physical straight-edge cover-glass or bezel overhang occluding the outer edges
    /// of the pixel grid (in logical pixels, rotated automatically with [`Self::rotation`]).
    pub const fn screen_insets(mut self, insets: SafeAreaInsets) -> Self {
        self.screen_insets = insets;
        self
    }

    /// Set the initial clockwise display rotation.
    pub const fn rotation(mut self, rotation: DisplayRotation) -> Self {
        self.rotation = rotation;
        self
    }

    /// Attach an input polling callback or [`InputSource`].
    pub fn input<J: InputSource>(self, input: J) -> FramebufSurfaceBuilder<F, J, S> {
        FramebufSurfaceBuilder {
            storage: self.storage,
            meta: self.meta,
            safe_area: self.safe_area,
            screen_radius: self.screen_radius,
            screen_insets: self.screen_insets,
            rotation: self.rotation,
            flush: self.flush,
            input,
        }
    }
}

impl<F: FlushHandler, I, S> FramebufSurfaceBuilder<F, I, S> {
    /// Replace the flush callback with a fallible handler returning
    /// `Result<(), RenderError>`.
    pub fn try_flush<G>(self, flush: G) -> FramebufSurfaceBuilder<FallibleFlush<G>, I, S>
    where
        G: FnMut(&[u8], PhysicalRect) -> Result<(), RenderError>,
    {
        FramebufSurfaceBuilder {
            storage: self.storage,
            meta: self.meta,
            safe_area: self.safe_area,
            screen_radius: self.screen_radius,
            screen_insets: self.screen_insets,
            rotation: self.rotation,
            flush: FallibleFlush(flush),
            input: self.input,
        }
    }

    /// Override the backbuffer persistence policy reported to [`crate::app::App`].
    pub fn persistence(mut self, persistence: BackbufferPersistence) -> Self {
        self.meta.persistence = persistence;
        self
    }
}

impl<I, B, T: PixelTransport<B>> FramebufSurfaceBuilder<TransportFlush, I, DmaSlots<B, T, 1>> {
    /// Override the backbuffer persistence policy for a single-slot transport
    /// surface (for example [`BackbufferPersistence::DoubleBuffered`] when the
    /// transport holds a separate front scanout buffer).
    pub fn persistence(mut self, persistence: BackbufferPersistence) -> Self {
        self.meta.persistence = persistence;
        self
    }
}

impl<I, B, T: PixelTransport<B>> FramebufSurfaceBuilder<TransportFlush, I, DmaSlots<B, T, 2>> {
    /// Mark this two-slot transport surface as [`BackbufferPersistence::Transient`]
    /// (for example a VSync-paced triple-buffered scanout pipeline where the
    /// transport retains a third front buffer).
    pub fn transient(mut self) -> Self {
        self.meta.persistence = BackbufferPersistence::Transient;
        self
    }
}

impl<F: FlushHandler, I: InputSource> FramebufSurfaceBuilder<F, I, OwnedStorage> {
    /// Allocate the owned `Vec<u8>` backing buffer and construct the surface.
    pub fn build(self) -> FramebufSurface<F, I, Vec<u8>> {
        let len = required_bytes(self.meta.width, self.meta.height, self.meta.format)
            .expect("framebuffer dimensions exceed addressable memory");
        let buf = alloc::vec![0u8; len];
        FramebufSurface {
            buf,
            meta: self.meta.normalized(),
            safe_area: self.safe_area,
            screen_radius: self.screen_radius,
            screen_insets: self.screen_insets,
            rotation: self.rotation,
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
        if self.meta.width == 0 || self.meta.height == 0 {
            return Err(FramebufError::ZeroDimensions);
        }
        let required = required_bytes(self.meta.width, self.meta.height, self.meta.format)?;
        let actual = self.storage.as_ref().len();
        if actual < required {
            return Err(FramebufError::BufferTooSmall { required, actual });
        }
        Ok(FramebufSurface {
            buf: self.storage,
            meta: self.meta.normalized(),
            safe_area: self.safe_area,
            screen_radius: self.screen_radius,
            screen_insets: self.screen_insets,
            rotation: self.rotation,
            flush_cb: self.flush,
            input: self.input,
        })
    }
}

impl<I: InputSource, B, T: PixelTransport<B>, const N: usize>
    FramebufSurfaceBuilder<TransportFlush, I, DmaSlots<B, T, N>>
{
    /// Validate dimensions and transport buffer capacity, then construct the
    /// asynchronous DMA/scanout framebuffer surface with zero heap allocations.
    pub fn build(
        self,
    ) -> Result<FramebufSurface<TransportFlush, I, DmaSlots<B, T, N>>, FramebufError> {
        if self.meta.width == 0 || self.meta.height == 0 {
            return Err(FramebufError::ZeroDimensions);
        }
        let required = required_bytes(self.meta.width, self.meta.height, self.meta.format)?;
        let actual = self.storage.ring.capacity_bytes();
        if actual < required {
            return Err(FramebufError::BufferTooSmall { required, actual });
        }
        Ok(FramebufSurface {
            buf: self.storage,
            meta: self.meta.normalized(),
            safe_area: self.safe_area,
            screen_radius: self.screen_radius,
            screen_insets: self.screen_insets,
            rotation: self.rotation,
            flush_cb: self.flush,
            input: self.input,
        })
    }
}

/// CPU-accessible framebuffer surface with pluggable storage (`Vec<u8>` by
/// default, caller-owned `&mut [u8]` / `[u8; N]` / `Box<[u8]>` via
/// [`FramebufSurface::from_buffer`], or zero-copy [`PixelTransport`] DMA slots
/// via [`FramebufSurface::with_transport`] / [`FramebufSurface::ping_pong`]),
/// flush callback or transport, and optional input source.
///
/// `width` / `height` are the **physical** framebuffer dimensions; HiDPI is
/// opt-in via [`FramebufSurfaceBuilder::scale`].
pub struct FramebufSurface<F, I = NoInput, S = Vec<u8>> {
    buf: S,
    meta: SurfaceMeta,
    safe_area: Option<SafeAreaInsets>,
    screen_radius: Fixed,
    screen_insets: SafeAreaInsets,
    rotation: DisplayRotation,
    flush_cb: F,
    input: I,
}

impl<F, I, S> FramebufSurface<F, I, S> {
    #[inline]
    fn rotated_physical_dims(&self) -> (u16, u16) {
        self.rotation.rotate_size(self.meta.width, self.meta.height)
    }

    #[inline]
    fn rotated_display_info(&self) -> DisplayInfo {
        let (pw, ph) = self.rotated_physical_dims();
        let (lw, lh) = logical_from_physical(pw, ph, self.meta.scale);
        DisplayInfo::new(lw, lh, self.meta.scale, self.meta.format)
    }

    /// Return the current clockwise display rotation.
    #[inline]
    pub const fn rotation(&self) -> DisplayRotation {
        self.rotation
    }

    /// Update the clockwise display rotation in-place without reallocating the
    /// backing framebuffer.
    #[inline]
    pub fn set_rotation(&mut self, rotation: DisplayRotation) {
        self.rotation = rotation;
    }

    /// Update the physical display corner radius in logical pixels.
    #[inline]
    pub fn set_screen_radius(&mut self, radius: Fixed) {
        self.screen_radius = radius.max(Fixed::ZERO);
    }

    /// Update the physical straight-edge screen occlusion insets in logical pixels.
    #[inline]
    pub fn set_screen_insets(&mut self, insets: SafeAreaInsets) {
        self.screen_insets = insets.clamp_non_negative();
    }

    /// Update the explicit safe-area override (`None` restores automatic `DisplayContour` derivation).
    #[inline]
    pub fn set_safe_area_insets(&mut self, insets: Option<SafeAreaInsets>) {
        self.safe_area = insets.map(SafeAreaInsets::clamp_non_negative);
    }

    #[inline]
    fn derived_safe_area(&self) -> SafeAreaInsets {
        match self.safe_area {
            Some(insets) => self.rotation.rotate_safe_area(insets),
            None => {
                let bezel = self
                    .rotation
                    .rotate_safe_area(self.screen_insets)
                    .clamp_non_negative();
                let radius = self.screen_radius.max(Fixed::ZERO);
                if !radius.is_positive() {
                    return bezel;
                }
                let info = self.rotated_display_info();
                let vis_w = (Fixed::from_int(i32::from(info.width)) - bezel.left - bezel.right)
                    .max(Fixed::ZERO);
                let vis_h = (Fixed::from_int(i32::from(info.height)) - bezel.top - bezel.bottom)
                    .max(Fixed::ZERO);
                let corner = super::DisplayContour::new(vis_w, vis_h, radius).inscribed_safe_area();
                SafeAreaInsets {
                    top: bezel.top + corner.top,
                    right: bezel.right + corner.right,
                    bottom: bezel.bottom + corner.bottom,
                    left: bezel.left + corner.left,
                }
            }
        }
    }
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
            meta: SurfaceMeta::new(
                physical_w,
                physical_h,
                ColorFormat::RGBA8888,
                BackbufferPersistence::Persistent,
            ),
            safe_area: None,
            screen_radius: Fixed::ZERO,
            screen_insets: SafeAreaInsets::ZERO,
            rotation: DisplayRotation::Deg0,
            flush: flush_cb,
            input: NoInput,
        }
    }

    /// Start configuring a zero-heap framebuffer backed by caller-owned storage
    /// (such as a static slice `&'a mut [u8]` or inline `[u8; N]`).
    pub fn from_buffer<S: AsRef<[u8]> + AsMut<[u8]>>(
        storage: S,
        physical_w: u16,
        physical_h: u16,
        format: ColorFormat,
        flush_cb: F,
    ) -> FramebufSurfaceBuilder<F, NoInput, S> {
        FramebufSurfaceBuilder {
            storage,
            meta: SurfaceMeta::new(
                physical_w,
                physical_h,
                format,
                BackbufferPersistence::Persistent,
            ),
            safe_area: None,
            screen_radius: Fixed::ZERO,
            screen_insets: SafeAreaInsets::ZERO,
            rotation: DisplayRotation::Deg0,
            flush: flush_cb,
            input: NoInput,
        }
    }
}

impl<B, T: PixelTransport<B>> FramebufSurface<TransportFlush, NoInput, DmaSlots<B, T, 1>> {
    /// Start configuring a single-buffer zero-copy DMA or scanout framebuffer
    /// surface backed by a [`PixelTransport`].
    ///
    /// Defaults to [`BackbufferPersistence::Persistent`]; call
    /// `.persistence(BackbufferPersistence::DoubleBuffered)` when `transport`
    /// owns a second front scanout buffer.
    pub fn with_transport(
        buf: B,
        physical_w: u16,
        physical_h: u16,
        format: ColorFormat,
        transport: T,
    ) -> FramebufSurfaceBuilder<TransportFlush, NoInput, DmaSlots<B, T, 1>> {
        FramebufSurfaceBuilder {
            storage: DmaSlots::new([buf], transport),
            meta: SurfaceMeta::new(
                physical_w,
                physical_h,
                format,
                BackbufferPersistence::Persistent,
            ),
            safe_area: None,
            screen_radius: Fixed::ZERO,
            screen_insets: SafeAreaInsets::ZERO,
            rotation: DisplayRotation::Deg0,
            flush: TransportFlush,
            input: NoInput,
        }
    }
}

impl<B, T: PixelTransport<B>> FramebufSurface<TransportFlush, NoInput, DmaSlots<B, T, 2>> {
    /// Start configuring a double-buffered ping-pong zero-copy DMA or scanout
    /// framebuffer surface backed by a [`PixelTransport`].
    ///
    /// Defaults to [`BackbufferPersistence::DoubleBuffered`] (buffer age 2),
    /// overlapping CPU rendering of frame `N + 1` with hardware transfer of
    /// frame `N` without copying between slots. Call `.transient()` if the
    /// transport owns a third front buffer for VSync-paced triple buffering.
    pub fn ping_pong(
        buf_a: B,
        buf_b: B,
        physical_w: u16,
        physical_h: u16,
        format: ColorFormat,
        transport: T,
    ) -> FramebufSurfaceBuilder<TransportFlush, NoInput, DmaSlots<B, T, 2>> {
        FramebufSurfaceBuilder {
            storage: DmaSlots::new([buf_a, buf_b], transport),
            meta: SurfaceMeta::new(
                physical_w,
                physical_h,
                format,
                BackbufferPersistence::DoubleBuffered,
            ),
            safe_area: None,
            screen_radius: Fixed::ZERO,
            screen_insets: SafeAreaInsets::ZERO,
            rotation: DisplayRotation::Deg0,
            flush: TransportFlush,
            input: NoInput,
        }
    }
}

impl<F, I> FramebufSurface<F, I, Vec<u8>> {
    /// Resize the owned physical backing framebuffer. No-op when dimensions match.
    pub fn resize(&mut self, physical_w: u16, physical_h: u16) {
        if self.meta.width == physical_w && self.meta.height == physical_h {
            return;
        }
        let len = required_bytes(physical_w, physical_h, self.meta.format)
            .expect("framebuffer dimensions exceed addressable memory");
        self.buf.clear();
        self.buf.resize(len, 0);
        self.meta.width = physical_w;
        self.meta.height = physical_h;
    }

    /// Reconfigure owned framebuffer physical dimensions, scale factor, and pixel format
    /// in place (for live preview/simulation hosts). Reallocates only when the byte size changes.
    pub fn reconfigure(
        &mut self,
        physical_w: u16,
        physical_h: u16,
        scale: Fixed,
        format: ColorFormat,
    ) {
        let scale = if scale > Fixed::ZERO {
            scale
        } else {
            Fixed::ONE
        };
        let pw = physical_w.max(1);
        let ph = physical_h.max(1);
        let len = required_bytes(pw, ph, format)
            .expect("framebuffer dimensions exceed addressable memory");
        if self.buf.len() != len {
            self.buf.clear();
            self.buf.resize(len, 0);
        } else if self.meta.width != pw || self.meta.height != ph || self.meta.format != format {
            self.buf.fill(0);
        }
        self.meta.width = pw;
        self.meta.height = ph;
        self.meta.scale = scale;
        self.meta.format = format;
    }
}

impl<F, I, S: AsRef<[u8]>> FramebufSurface<F, I, S> {
    /// Borrow the active physical pixel bytes (`width * height * bytes_per_pixel`).
    pub fn pixels(&self) -> &[u8] {
        let len = self.meta.frame_bytes();
        &self.buf.as_ref()[..len]
    }
}

impl<I, B, T: PixelTransport<B>, const N: usize>
    FramebufSurface<TransportFlush, I, DmaSlots<B, T, N>>
{
    /// Wait for any in-flight hardware transfer to finish and return the first
    /// pending transport error, if any.
    ///
    /// Always drains active hardware transfers before returning so the bus and
    /// chip-select are guaranteed idle when this call finishes.
    pub fn wait_idle(&mut self) -> Result<(), RenderError> {
        let drain = self.buf.ring.drain_active();
        if drain.is_err() {
            self.buf.invalidate();
        }
        match self.buf.deferred_error.take() {
            Some(err) => Err(err),
            None => drain,
        }
    }

    #[inline]
    fn prev_frame_slot(&self) -> Option<usize> {
        if N != 2
            || self.meta.persistence != BackbufferPersistence::DoubleBuffered
            || !self.buf.has_submitted_any
            || self.buf.needs_redraw
        {
            return None;
        }
        let slot = if self.buf.submitted_current {
            self.buf.drawing_slot
        } else {
            (self.buf.drawing_slot + 1) % N
        };
        self.buf
            .ring
            .has_readable_slot(slot, self.meta.frame_bytes())
            .then_some(slot)
    }

    /// Borrow the underlying [`PixelTransport`].
    #[inline]
    pub const fn transport(&self) -> &T {
        self.buf.ring.transport()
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

impl<I: InputSource, B, T: PixelTransport<B>, const N: usize> DefaultRenderer
    for FramebufSurface<TransportFlush, I, DmaSlots<B, T, N>>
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
        self.rotated_display_info()
    }

    fn physical_size(&self) -> (u32, u32) {
        let (pw, ph) = self.rotated_physical_dims();
        (u32::from(pw), u32::from(ph))
    }

    fn display_rotation(&self) -> DisplayRotation {
        self.rotation
    }

    fn set_display_rotation(&mut self, rotation: DisplayRotation) -> bool {
        self.rotation = rotation;
        true
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        let len = self.meta.frame_bytes();
        self.flush_cb.flush(&self.buf.as_ref()[..len], area)
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.input.poll()
    }

    fn persistence(&self) -> BackbufferPersistence {
        self.meta.persistence
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        self.meta.redraw_strategy
    }

    fn host_capabilities(&self) -> HostCapabilities {
        self.meta.host_capabilities()
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        self.derived_safe_area()
    }

    fn screen_radius(&self) -> Fixed {
        self.screen_radius.max(Fixed::ZERO)
    }

    fn screen_insets(&self) -> SafeAreaInsets {
        self.rotation
            .rotate_safe_area(self.screen_insets)
            .clamp_non_negative()
    }
}

impl<F: FlushHandler, I: InputSource, S: AsRef<[u8]> + AsMut<[u8]>> FramebufferAccess
    for FramebufSurface<F, I, S>
{
    fn framebuffer(&mut self) -> Texture<'_> {
        let len = self.meta.frame_bytes();
        let (pw, ph) = self.rotated_physical_dims();
        Texture::new(&mut self.buf.as_mut()[..len], pw, ph, self.meta.format)
            .expect("valid pixel storage")
    }
}

impl<I: InputSource, B, T: PixelTransport<B>, const N: usize> Surface
    for FramebufSurface<TransportFlush, I, DmaSlots<B, T, N>>
{
    fn display_info(&self) -> DisplayInfo {
        self.rotated_display_info()
    }

    fn physical_size(&self) -> (u32, u32) {
        let (pw, ph) = self.rotated_physical_dims();
        (u32::from(pw), u32::from(ph))
    }

    fn display_rotation(&self) -> DisplayRotation {
        self.rotation
    }

    fn set_display_rotation(&mut self, rotation: DisplayRotation) -> bool {
        if self.rotation != rotation {
            self.rotation = rotation;
            self.buf.invalidate();
        }
        true
    }

    fn begin_flush(&mut self) -> Result<(), RenderError> {
        if let Some(err) = self.buf.deferred_error.take() {
            return Err(err);
        }
        if self.buf.ring.has_checked_out() {
            return Err(RenderError::InvalidScope);
        }
        let next_slot = if self.buf.submitted_current {
            (self.buf.drawing_slot + 1) % N
        } else {
            self.buf.drawing_slot
        };
        let frame_bytes = self.meta.frame_bytes();
        if let Err(err) = self.buf.ring.begin_slot(next_slot, frame_bytes) {
            self.buf.invalidate();
            return Err(err);
        }
        self.buf.drawing_slot = next_slot;
        self.buf.submitted_current = false;
        self.buf.pending_len = 0;
        Ok(())
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        if !self.buf.ring.is_slot_checked_out(self.buf.drawing_slot) {
            return Err(RenderError::InvalidScope);
        }
        let (pw, ph) = self.rotated_physical_dims();
        let screen = PhysicalRect::from_size(pw, ph);
        let Some(clipped) = area.intersection(screen) else {
            return Ok(());
        };
        if self.buf.pending_len < self.buf.pending_regions.len() {
            self.buf.pending_regions[self.buf.pending_len] = clipped;
            self.buf.pending_len += 1;
        } else {
            let mut merged = clipped;
            for &rect in &self.buf.pending_regions[..self.buf.pending_len] {
                merged = merged.union(rect);
            }
            self.buf.pending_regions[0] = merged;
            self.buf.pending_len = 1;
        }
        Ok(())
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        if !self.buf.ring.is_slot_checked_out(self.buf.drawing_slot) {
            return Err(RenderError::InvalidScope);
        }
        if self.buf.pending_len == 0 {
            self.buf.ring.release_checked_out(self.buf.drawing_slot);
            return Ok(());
        }
        let (pw, ph) = self.rotated_physical_dims();
        let buffer_rect = PhysicalRect::from_size(pw, ph);
        let stride_bytes = usize::from(pw) * self.meta.format.bytes_per_pixel();
        let frame = TransferFrame::new(
            self.meta.format,
            buffer_rect,
            stride_bytes,
            &self.buf.pending_regions[..self.buf.pending_len],
        )
        .with_rotation(self.rotation);
        let res = self.buf.ring.submit(self.buf.drawing_slot, None, frame);
        self.buf.pending_len = 0;
        match res {
            Ok(()) => {
                self.buf.submitted_current = true;
                self.buf.has_submitted_any = true;
                self.buf.needs_redraw = false;
                Ok(())
            }
            Err(err) => {
                self.buf.invalidate();
                Err(err)
            }
        }
    }

    fn abort_flush(&mut self) {
        self.buf.pending_len = 0;
        self.buf.ring.release_checked_out(self.buf.drawing_slot);
    }

    fn frame_end(&mut self) -> Result<(), RenderError> {
        match self.buf.ring.poll_done() {
            Ok(_) => Ok(()),
            Err(err) => {
                self.buf.invalidate();
                self.buf.deferred_error.get_or_insert(err);
                Err(err)
            }
        }
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.input.poll()
    }

    fn persistence(&self) -> BackbufferPersistence {
        self.meta.persistence
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        self.meta.redraw_strategy
    }

    fn needs_redraw(&self) -> bool {
        self.buf.needs_redraw
    }

    fn buffer_count(&self) -> usize {
        1
    }

    fn host_capabilities(&self) -> HostCapabilities {
        self.meta.host_capabilities()
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        self.derived_safe_area()
    }

    fn screen_radius(&self) -> Fixed {
        self.screen_radius.max(Fixed::ZERO)
    }

    fn screen_insets(&self) -> SafeAreaInsets {
        self.rotation
            .rotate_safe_area(self.screen_insets)
            .clamp_non_negative()
    }
}

impl<I: InputSource, B, T: PixelTransport<B>, const N: usize> FramebufferAccess
    for FramebufSurface<TransportFlush, I, DmaSlots<B, T, N>>
{
    fn framebuffer(&mut self) -> Texture<'_> {
        let len = self.meta.frame_bytes();
        let (pw, ph) = self.rotated_physical_dims();
        let (bytes, drain_err) = self
            .buf
            .ring
            .slot_slice_mut(self.buf.drawing_slot, len)
            .expect("DMA framebuffer slot unavailable");
        if let Some(err) = drain_err {
            self.buf.needs_redraw = true;
            self.buf.has_submitted_any = false;
            self.buf.deferred_error.get_or_insert(err);
        }
        Texture::new(bytes, pw, ph, self.meta.format).expect("valid pixel storage")
    }

    fn try_framebuffer(&mut self) -> Result<Texture<'_>, RenderError> {
        let len = self.meta.frame_bytes();
        let (pw, ph) = self.rotated_physical_dims();
        let (bytes, drain_err) = self.buf.ring.slot_slice_mut(self.buf.drawing_slot, len)?;
        if let Some(err) = drain_err {
            self.buf.needs_redraw = true;
            self.buf.has_submitted_any = false;
            return Err(err);
        }
        Texture::new(bytes, pw, ph, self.meta.format)
    }

    fn has_prev_framebuffer(&self) -> bool {
        self.prev_frame_slot().is_some()
    }

    fn try_framebuffer_with_prev(
        &mut self,
    ) -> Result<(Texture<'_>, Option<Texture<'_>>), RenderError> {
        let len = self.meta.frame_bytes();
        let (pw, ph) = self.rotated_physical_dims();
        let prev_slot = self
            .prev_frame_slot()
            .filter(|&slot| slot != self.buf.drawing_slot);
        let (bytes, prev_bytes, drain_err) =
            self.buf
                .ring
                .slot_slice_mut_with_prev(self.buf.drawing_slot, prev_slot, len)?;
        if let Some(err) = drain_err {
            self.buf.needs_redraw = true;
            self.buf.has_submitted_any = false;
            return Err(err);
        }
        let cur = Texture::new(bytes, pw, ph, self.meta.format)?;
        let prev = match prev_bytes {
            Some(slice) => Some(Texture::from_ref(slice, pw, ph, self.meta.format)?),
            None => None,
        };
        Ok((cur, prev))
    }

    fn all_buffers(&mut self) -> Vec<Texture<'_>> {
        if self.buf.ring.has_active_transfer() {
            return Vec::new();
        }
        match self.try_framebuffer() {
            Ok(tex) => alloc::vec![tex],
            Err(_) => Vec::new(),
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/framebuf.rs"]
mod tests;
