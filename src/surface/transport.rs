//! Ownership-transferring pixel transport abstraction shared by full-frame
//! ([`super::framebuf::FramebufSurface`]) and band-rendered
//! ([`super::band::BandSurface`]) surfaces.

use core::ops::Range;

use crate::render::RenderError;
use crate::render::texture::ColorFormat;
use crate::surface::DisplayRotation;
use crate::types::PhysicalRect;

/// Physical layout and buffer-origin metadata for pixel data inside a transfer
/// buffer `Buf`.
///
/// Invariants guaranteed by `mirui` surfaces:
/// - `regions` is non-empty; every rectangle in `regions` is non-empty and
///   contained in `buffer_rect`.
/// - `stride_bytes >= usize::from(buffer_rect.width()) * format.bytes_per_pixel()`.
#[non_exhaustive]
#[derive(Clone, Copy, Debug)]
pub struct TransferFrame<'a> {
    pub format: ColorFormat,
    /// Physical screen rectangle represented by the backing buffer `Buf`:
    /// - Band surfaces: the active strip (`byte 0` corresponds to `(buffer_rect.x(), buffer_rect.y())`).
    /// - Full-frame surfaces: `PhysicalRect::from_size(width, height)` (`byte 0` corresponds to `(0, 0)`).
    pub buffer_rect: PhysicalRect,
    /// Row stride of `Buf` in bytes:
    /// - Band surfaces: tightly packed `usize::from(buffer_rect.width()) * format.bytes_per_pixel()`.
    /// - Full-frame surfaces: `usize::from(width) * format.bytes_per_pixel()`.
    pub stride_bytes: usize,
    /// Non-empty physical screen regions updated in this transfer, clipped
    /// within `buffer_rect`:
    /// - Band surfaces always pass a 1-element slice `&[strip_area]`.
    /// - Full-frame surfaces pass `1..=16` physical dirty regions.
    pub regions: &'a [PhysicalRect],
    /// Current surface display rotation applied to `buffer_rect` and `regions`.
    ///
    /// Transports targeting a fixed-orientation physical panel (such as a QSPI
    /// AMOLED without MADCTL swap) can rotate `regions` from logical buffer
    /// coordinates back to native panel coordinates during DMA packing.
    pub rotation: DisplayRotation,
}

impl<'a> TransferFrame<'a> {
    /// Construct a [`TransferFrame`] from explicit layout metadata and dirty regions.
    #[inline]
    pub const fn new(
        format: ColorFormat,
        buffer_rect: PhysicalRect,
        stride_bytes: usize,
        regions: &'a [PhysicalRect],
    ) -> Self {
        Self {
            format,
            buffer_rect,
            stride_bytes,
            regions,
            rotation: DisplayRotation::Deg0,
        }
    }

    /// Attach the surface's active [`DisplayRotation`] to this transfer frame.
    #[inline]
    pub const fn with_rotation(mut self, rotation: DisplayRotation) -> Self {
        self.rotation = rotation;
        self
    }

    /// Bounding rectangle enclosing all non-empty entries in `regions`, or
    /// [`PhysicalRect::EMPTY`] when `regions` has no non-empty rectangles.
    pub fn bounding_rect(&self) -> PhysicalRect {
        let mut bounds = PhysicalRect::EMPTY;
        for &rect in self.regions {
            if !rect.is_empty() {
                bounds = bounds.union(rect);
            }
        }
        bounds
    }

    /// Byte range inside `Buf` covering `rect` when `rect` spans the full width
    /// of `buffer_rect` with tightly packed rows (`stride_bytes == width * bpp`).
    ///
    /// Returns `None` if `rect` is empty, extends outside `buffer_rect`, does
    /// not match `buffer_rect`'s horizontal span, if `stride_bytes` has row
    /// padding or is malformed, or if byte offset arithmetic overflows `usize`.
    pub fn contiguous_range(&self, rect: PhysicalRect) -> Option<Range<usize>> {
        if rect.is_empty() {
            return None;
        }
        let br = self.buffer_rect;
        if rect.intersection(br) != Some(rect) {
            return None;
        }
        if rect.x() != br.x() || rect.width() != br.width() {
            return None;
        }
        let bpp = self.format.bytes_per_pixel();
        if usize::from(rect.width()).checked_mul(bpp) != Some(self.stride_bytes) {
            return None;
        }
        let y_off = usize::from(rect.y() - br.y());
        let start = y_off.checked_mul(self.stride_bytes)?;
        let len = usize::from(rect.height()).checked_mul(self.stride_bytes)?;
        let end = start.checked_add(len)?;
        Some(start..end)
    }

    /// Byte length from offset `0` of `Buf` when `regions` has a single
    /// tightly packed region starting at `buffer_rect`'s origin.
    ///
    /// Band surfaces always satisfy this (`Some(strip_bytes)`). Full-frame
    /// surfaces return `Some` only for a single full-width region starting at
    /// row `0`, preventing accidental offset-`0` transmission of lower rows.
    pub fn packed_len(&self) -> Option<usize> {
        if self.regions.len() != 1 {
            return None;
        }
        let range = self.contiguous_range(self.regions[0])?;
        (range.start == 0).then_some(range.end)
    }

    /// Full-width horizontal slab enclosing all `regions` together with its
    /// contiguous byte range inside `Buf`.
    ///
    /// Useful for 1D offset-capable SPI/QSPI DMA controllers that prefer one
    /// contiguous transfer covering the bounding row band without extra CPU
    /// redraw.
    pub fn contiguous_row_band(&self) -> Option<(PhysicalRect, Range<usize>)> {
        let bounds = self.bounding_rect();
        if bounds.is_empty() {
            return None;
        }
        let br = self.buffer_rect;
        if bounds.intersection(br) != Some(bounds) {
            return None;
        }
        let slab = PhysicalRect::new(br.x(), bounds.y(), br.width(), bounds.height())?;
        let range = self.contiguous_range(slab)?;
        Some((slab, range))
    }

    /// Zero-allocation iterator yielding the per-row byte range inside `Buf`
    /// for every scanline of `rect`.
    ///
    /// Yields zero items when `rect` is empty, extends outside `buffer_rect`,
    /// when `stride_bytes` is smaller than `buffer_rect.width() * bpp`, or when
    /// the last row's end offset would overflow `usize`.
    pub fn row_ranges(&self, rect: PhysicalRect) -> impl Iterator<Item = Range<usize>> + use<> {
        let empty = RowRanges {
            next_start: 0,
            row_len: 0,
            stride_bytes: 0,
            remaining: 0,
        };
        if rect.is_empty() {
            return empty;
        }
        let br = self.buffer_rect;
        if rect.intersection(br) != Some(rect) {
            return empty;
        }
        let bpp = self.format.bytes_per_pixel();
        let Some(min_stride) = usize::from(br.width()).checked_mul(bpp) else {
            return empty;
        };
        if self.stride_bytes < min_stride {
            return empty;
        }
        let Some(x_off) = usize::from(rect.x() - br.x()).checked_mul(bpp) else {
            return empty;
        };
        let Some(row_len) = usize::from(rect.width()).checked_mul(bpp) else {
            return empty;
        };
        let first_row = usize::from(rect.y() - br.y());
        let last_row = usize::from(rect.bottom() - br.y() - 1);
        let Some(_last_end) = last_row
            .checked_mul(self.stride_bytes)
            .and_then(|base| base.checked_add(x_off))
            .and_then(|start| start.checked_add(row_len))
        else {
            return empty;
        };
        let Some(first_start) = first_row
            .checked_mul(self.stride_bytes)
            .and_then(|base| base.checked_add(x_off))
        else {
            return empty;
        };
        RowRanges {
            next_start: first_start,
            row_len,
            stride_bytes: self.stride_bytes,
            remaining: usize::from(rect.height()),
        }
    }
}

struct RowRanges {
    next_start: usize,
    row_len: usize,
    stride_bytes: usize,
    remaining: usize,
}

impl Iterator for RowRanges {
    type Item = Range<usize>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let start = self.next_start;
        let end = start + self.row_len;
        self.remaining -= 1;
        if self.remaining > 0 {
            self.next_start += self.stride_bytes;
        }
        Some(start..end)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for RowRanges {}
impl core::iter::FusedIterator for RowRanges {}

/// Ownership-transferring DMA or scanout transport shared by both
/// [`super::framebuf::FramebufSurface`] and [`super::band::BandSurface`].
///
/// Slice projection ([`Self::buffer_slice`] / [`Self::buffer_slice_mut`]) lives
/// on the transport trait itself so hardware DMA buffer types that do not
/// implement `AsRef<[u8]>` / `AsMut<[u8]>` work directly without wrapper types
/// or orphan-rule conflicts.
///
/// # Contracts
/// - After [`Self::wait`] returns `Buf`, [`Self::buffer_slice_mut`] must expose
///   at least the initial byte length observed when the surface was constructed.
/// - On targets with a data cache (such as Cortex-M7 or external PSRAM with
///   D-Cache), callers must align `Buf`'s base address and byte length to
///   cache-line granularity (for example `#[repr(align(32))]`) and clean
///   `frame.regions` (or [`TransferFrame::contiguous_row_band`]) inside
///   [`Self::start`] before arming hardware DMA.
/// - [`Self::Transfer`]'s `Drop` implementation must cancel or await hardware
///   completion before releasing `Buf` so hardware never reads freed or reused
///   memory.
pub trait PixelTransport<Buf> {
    type Transfer;

    fn buffer_slice(buf: &Buf) -> &[u8];
    fn buffer_slice_mut(buf: &mut Buf) -> &mut [u8];

    fn start(
        &mut self,
        buf: Buf,
        frame: TransferFrame<'_>,
    ) -> Result<Self::Transfer, (Buf, RenderError)>;

    fn wait(&mut self, transfer: Self::Transfer) -> Result<Buf, (Buf, RenderError)>;

    /// Non-blocking completion probe polled by [`super::Surface::frame_end`].
    ///
    /// Return `true` when [`Self::wait`] can complete immediately without
    /// blocking (for example when a hardware DMA transfer has finished),
    /// allowing chip-select de-assertion and peripheral release on idle frames
    /// without stalling active overlapping transfers.
    fn is_done(&self, _transfer: &Self::Transfer) -> bool {
        false
    }

    /// Optional read-only pixel view of an in-flight transfer buffer.
    ///
    /// Transports that retain safe read-only access to the outgoing buffer
    /// during asynchronous scanout can expose its slice here so
    /// double-buffered surfaces can copy unchanged scroll regions directly
    /// from the previous frame (`N - 1`) into the next frame (`N`).
    fn transfer_slice(_transfer: &Self::Transfer) -> Option<&[u8]> {
        None
    }
}

pub(crate) type SlotSliceWithPrev<'a> = (&'a mut [u8], Option<&'a [u8]>, Option<RenderError>);

pub(crate) enum RingSlot<B> {
    Ready(B),
    CheckedOut { buf: B, area: Option<PhysicalRect> },
    InFlight,
    Vacant,
}

/// Shared 1- or 2-slot ownership ring coordinating CPU rendering and a single
/// in-flight hardware [`PixelTransport`] transfer.
pub(crate) struct TransportRing<B, T: PixelTransport<B>, const N: usize> {
    slots: [RingSlot<B>; N],
    transport: T,
    active_transfer: Option<(u8, T::Transfer)>,
    capacity_bytes: usize,
}

impl<B, T: PixelTransport<B>, const N: usize> TransportRing<B, T, N> {
    pub(crate) fn new(bufs: [B; N], transport: T) -> Self {
        const {
            assert!(N == 1 || N == 2);
        }
        let mut capacity_bytes = usize::MAX;
        for buf in &bufs {
            capacity_bytes = capacity_bytes.min(T::buffer_slice(buf).len());
        }
        let slots = bufs.map(RingSlot::Ready);
        Self {
            slots,
            transport,
            active_transfer: None,
            capacity_bytes,
        }
    }

    #[inline]
    pub(crate) const fn capacity_bytes(&self) -> usize {
        self.capacity_bytes
    }

    #[inline]
    pub(crate) const fn transport(&self) -> &T {
        &self.transport
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    #[inline]
    pub(crate) fn has_checked_out(&self) -> bool {
        self.slots
            .iter()
            .any(|slot| matches!(slot, RingSlot::CheckedOut { .. }))
    }

    #[inline]
    pub(crate) fn is_slot_checked_out(&self, slot: usize) -> bool {
        matches!(self.slots.get(slot), Some(RingSlot::CheckedOut { .. }))
    }

    #[inline]
    pub(crate) const fn has_active_transfer(&self) -> bool {
        self.active_transfer.is_some()
    }

    /// Whether `slot` can currently be borrowed read-only for at least
    /// `required_bytes` (either idle in `Ready` or in-flight with a transport
    /// that exposes [`PixelTransport::transfer_slice`]).
    #[inline]
    pub(crate) fn has_readable_slot(&self, slot: usize, required_bytes: usize) -> bool {
        match self.slots.get(slot) {
            Some(RingSlot::Ready(buf)) => T::buffer_slice(buf).len() >= required_bytes,
            Some(RingSlot::InFlight) => self.active_transfer.as_ref().is_some_and(|(idx, tx)| {
                usize::from(*idx) == slot
                    && T::transfer_slice(tx).is_some_and(|slice| slice.len() >= required_bytes)
            }),
            _ => false,
        }
    }

    /// Wait for any active transfer to finish and return its buffer to `Ready`.
    pub(crate) fn drain_active(&mut self) -> Result<(), RenderError> {
        let Some((slot_idx, tx)) = self.active_transfer.take() else {
            return Ok(());
        };
        let idx = usize::from(slot_idx);
        // Mark Vacant before calling wait() so an unwinding transport cannot
        // leave the slot stuck in InFlight with no active transfer.
        self.slots[idx] = RingSlot::Vacant;
        match self.transport.wait(tx) {
            Ok(buf) => {
                self.slots[idx] = RingSlot::Ready(buf);
                Ok(())
            }
            Err((buf, err)) => {
                self.slots[idx] = RingSlot::Ready(buf);
                Err(err)
            }
        }
    }

    /// Drain the active transfer without blocking if `transport.is_done()` reports
    /// completion. Returns `Ok(true)` when a transfer was retired.
    pub(crate) fn poll_done(&mut self) -> Result<bool, RenderError> {
        if let Some((_, ref tx)) = self.active_transfer
            && self.transport.is_done(tx)
        {
            self.drain_active()?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Acquire `slot` for band rendering over `area`, returning a slice of
    /// exactly `required_bytes`.
    pub(crate) fn acquire_band(
        &mut self,
        slot: usize,
        area: PhysicalRect,
        required_bytes: usize,
    ) -> Result<&mut [u8], RenderError> {
        if slot >= N || self.has_checked_out() {
            return Err(RenderError::InvalidScope);
        }
        if area.is_empty() || required_bytes > self.capacity_bytes {
            return Err(RenderError::InvalidGeometry);
        }
        if matches!(self.slots[slot], RingSlot::InFlight) {
            self.drain_active()?;
        }
        match core::mem::replace(&mut self.slots[slot], RingSlot::Vacant) {
            RingSlot::Ready(mut buf) => {
                if T::buffer_slice_mut(&mut buf).len() < required_bytes {
                    self.slots[slot] = RingSlot::Ready(buf);
                    return Err(RenderError::InvalidGeometry);
                }
                self.slots[slot] = RingSlot::CheckedOut {
                    buf,
                    area: Some(area),
                };
                match &mut self.slots[slot] {
                    RingSlot::CheckedOut { buf, .. } => {
                        Ok(&mut T::buffer_slice_mut(buf)[..required_bytes])
                    }
                    _ => unreachable!(),
                }
            }
            RingSlot::Vacant => Err(RenderError::BackendFailure),
            other => {
                self.slots[slot] = other;
                Err(RenderError::BackendFailure)
            }
        }
    }

    /// Check out `slot` for a full-frame flush cycle.
    pub(crate) fn begin_slot(
        &mut self,
        slot: usize,
        required_bytes: usize,
    ) -> Result<(), RenderError> {
        if slot >= N || self.has_checked_out() {
            return Err(RenderError::InvalidScope);
        }
        if required_bytes > self.capacity_bytes {
            return Err(RenderError::InvalidGeometry);
        }
        if matches!(self.slots[slot], RingSlot::InFlight) {
            self.drain_active()?;
        }
        match core::mem::replace(&mut self.slots[slot], RingSlot::Vacant) {
            RingSlot::Ready(mut buf) => {
                if T::buffer_slice_mut(&mut buf).len() < required_bytes {
                    self.slots[slot] = RingSlot::Ready(buf);
                    return Err(RenderError::InvalidGeometry);
                }
                self.slots[slot] = RingSlot::CheckedOut { buf, area: None };
                Ok(())
            }
            RingSlot::Vacant => Err(RenderError::BackendFailure),
            other => {
                self.slots[slot] = other;
                Err(RenderError::BackendFailure)
            }
        }
    }

    #[inline]
    fn mutable_slot_slice(
        slot: &mut RingSlot<B>,
        required_bytes: usize,
        drain_err: Option<RenderError>,
    ) -> Result<&mut [u8], RenderError> {
        match slot {
            RingSlot::CheckedOut { buf, .. } | RingSlot::Ready(buf) => {
                let slice = T::buffer_slice_mut(buf);
                if slice.len() < required_bytes {
                    return Err(RenderError::InvalidGeometry);
                }
                Ok(&mut slice[..required_bytes])
            }
            RingSlot::Vacant | RingSlot::InFlight => {
                Err(drain_err.unwrap_or(RenderError::BackendFailure))
            }
        }
    }

    /// Borrow `slot`'s mutable pixel slice (`required_bytes`), draining an
    /// in-flight transfer on `slot` if necessary and surfacing any drain error
    /// alongside the recovered slice.
    pub(crate) fn slot_slice_mut(
        &mut self,
        slot: usize,
        required_bytes: usize,
    ) -> Result<(&mut [u8], Option<RenderError>), RenderError> {
        let (cur, _, drain_err) = self.slot_slice_mut_with_prev(slot, None, required_bytes)?;
        Ok((cur, drain_err))
    }

    /// Borrow `slot`'s mutable pixel slice together with an optional read-only
    /// slice of another slot (`prev_slot`), draining an in-flight transfer on
    /// `slot` if necessary while leaving an in-flight transfer on `prev_slot`
    /// untouched.
    pub(crate) fn slot_slice_mut_with_prev(
        &mut self,
        slot: usize,
        prev_slot: Option<usize>,
        required_bytes: usize,
    ) -> Result<SlotSliceWithPrev<'_>, RenderError> {
        if slot >= N {
            return Err(RenderError::InvalidScope);
        }
        let mut drain_err = None;
        if matches!(self.slots[slot], RingSlot::InFlight)
            && let Err(err) = self.drain_active()
        {
            drain_err = Some(err);
        }
        let Some(prev) = prev_slot.filter(|&p| p < N && p != slot) else {
            let cur = Self::mutable_slot_slice(&mut self.slots[slot], required_bytes, drain_err)?;
            return Ok((cur, None, drain_err));
        };
        if matches!(self.slots[prev], RingSlot::InFlight) {
            let prev_slice = self
                .active_transfer
                .as_ref()
                .filter(|(idx, _)| usize::from(*idx) == prev)
                .and_then(|(_, tx)| T::transfer_slice(tx))
                .filter(|slice| slice.len() >= required_bytes)
                .map(|slice| &slice[..required_bytes]);
            let cur = Self::mutable_slot_slice(&mut self.slots[slot], required_bytes, drain_err)?;
            return Ok((cur, prev_slice, drain_err));
        }
        let (cur_slot, prev_ref) = if slot < prev {
            let (left, right) = self.slots.split_at_mut(prev);
            (&mut left[slot], &right[0])
        } else {
            let (left, right) = self.slots.split_at_mut(slot);
            (&mut right[0], &left[prev])
        };
        let prev_slice = match prev_ref {
            RingSlot::Ready(buf) => {
                let slice = T::buffer_slice(buf);
                (slice.len() >= required_bytes).then(|| &slice[..required_bytes])
            }
            _ => None,
        };
        let cur = Self::mutable_slot_slice(cur_slot, required_bytes, drain_err)?;
        Ok((cur, prev_slice, drain_err))
    }

    /// Return a checked-out `slot` to `Ready` without touching any in-flight
    /// transfer on another slot.
    pub(crate) fn release_checked_out(&mut self, slot: usize) {
        if matches!(self.slots.get(slot), Some(RingSlot::CheckedOut { .. }))
            && let RingSlot::CheckedOut { buf, .. } =
                core::mem::replace(&mut self.slots[slot], RingSlot::Vacant)
        {
            self.slots[slot] = RingSlot::Ready(buf);
        }
    }

    /// Hand `slot`'s checked-out buffer to `transport.start(buf, frame)`.
    ///
    /// Drains any earlier active transfer on the other slot first so at most
    /// one hardware transfer is in flight at any time.
    pub(crate) fn submit(
        &mut self,
        slot: usize,
        expected_area: Option<PhysicalRect>,
        frame: TransferFrame<'_>,
    ) -> Result<(), RenderError> {
        match self.slots.get(slot) {
            Some(RingSlot::CheckedOut { area, .. }) if *area == expected_area => {}
            _ => return Err(RenderError::InvalidScope),
        }
        if let Err(err) = self.drain_active() {
            self.release_checked_out(slot);
            return Err(err);
        }
        let buf = match core::mem::replace(&mut self.slots[slot], RingSlot::Vacant) {
            RingSlot::CheckedOut { buf, .. } => buf,
            other => {
                self.slots[slot] = other;
                return Err(RenderError::InvalidScope);
            }
        };
        match self.transport.start(buf, frame) {
            Ok(tx) => {
                self.slots[slot] = RingSlot::InFlight;
                self.active_transfer = Some((slot as u8, tx));
                Ok(())
            }
            Err((buf, err)) => {
                self.slots[slot] = RingSlot::Ready(buf);
                Err(err)
            }
        }
    }

    /// Release all checked-out slots back to `Ready` and drain any active
    /// hardware transfer, returning any wait error.
    pub(crate) fn abort_and_drain(&mut self) -> Result<(), RenderError> {
        for slot in &mut self.slots {
            if matches!(slot, RingSlot::CheckedOut { .. })
                && let RingSlot::CheckedOut { buf, .. } = core::mem::replace(slot, RingSlot::Vacant)
            {
                *slot = RingSlot::Ready(buf);
            }
        }
        self.drain_active()
    }
}

impl<B, T: PixelTransport<B>, const N: usize> Drop for TransportRing<B, T, N> {
    fn drop(&mut self) {
        let _ = self.abort_and_drain();
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/transport.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../proofs/kani/surface/transport.rs"]
mod kani_proofs;
