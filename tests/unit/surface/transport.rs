use super::*;
use alloc::vec;
use alloc::vec::Vec;

/// Custom DMA buffer intentionally NOT implementing `AsRef<[u8]>` or `AsMut<[u8]>`,
/// verifying `PixelTransport` avoids orphan-rule wrappers.
#[derive(Debug)]
struct RawDmaBuf {
    data: Vec<u8>,
}

impl RawDmaBuf {
    fn new(len: usize) -> Self {
        Self { data: vec![0; len] }
    }
}

#[derive(Debug)]
struct MockTransfer {
    buf: RawDmaBuf,
    done: bool,
    fail_wait: Option<RenderError>,
    shrink_on_wait: Option<usize>,
    panic_on_wait: bool,
}

#[derive(Default)]
struct MockTransport {
    started: Vec<(PhysicalRect, Vec<PhysicalRect>, Option<usize>, usize)>,
    waits: usize,
    fail_next_start: Option<RenderError>,
    fail_next_wait: Option<RenderError>,
    shrink_next_wait: Option<usize>,
    mark_done_immediately: bool,
    panic_next_wait: bool,
}

impl PixelTransport<RawDmaBuf> for MockTransport {
    type Transfer = MockTransfer;

    fn buffer_slice(buf: &RawDmaBuf) -> &[u8] {
        &buf.data
    }

    fn buffer_slice_mut(buf: &mut RawDmaBuf) -> &mut [u8] {
        &mut buf.data
    }

    fn start(
        &mut self,
        buf: RawDmaBuf,
        frame: TransferFrame<'_>,
    ) -> Result<Self::Transfer, (RawDmaBuf, RenderError)> {
        if let Some(err) = self.fail_next_start.take() {
            return Err((buf, err));
        }
        self.started.push((
            frame.buffer_rect,
            frame.regions.to_vec(),
            frame.packed_len(),
            frame.stride_bytes,
        ));
        Ok(MockTransfer {
            buf,
            done: self.mark_done_immediately,
            fail_wait: self.fail_next_wait.take(),
            shrink_on_wait: self.shrink_next_wait.take(),
            panic_on_wait: core::mem::take(&mut self.panic_next_wait),
        })
    }

    fn wait(
        &mut self,
        mut transfer: Self::Transfer,
    ) -> Result<RawDmaBuf, (RawDmaBuf, RenderError)> {
        self.waits += 1;
        if transfer.panic_on_wait {
            panic!("simulated transport wait panic");
        }
        if let Some(new_len) = transfer.shrink_on_wait {
            transfer.buf.data.truncate(new_len);
        }
        if let Some(err) = transfer.fail_wait {
            return Err((transfer.buf, err));
        }
        Ok(transfer.buf)
    }

    fn is_done(&self, transfer: &Self::Transfer) -> bool {
        transfer.done
    }
}

#[test]
fn transfer_frame_helpers_handle_bands_full_frames_padding_and_overflow() {
    // Band surface: origin at (10, 20), 8x4 RGB565 tightly packed.
    let strip = PhysicalRect::new(10, 20, 8, 4).unwrap();
    let regions = [strip];
    let band_frame = TransferFrame::new(ColorFormat::RGB565, strip, 16, &regions);
    assert_eq!(band_frame.bounding_rect(), strip);
    assert_eq!(band_frame.contiguous_range(strip), Some(0..64));
    assert_eq!(band_frame.packed_len(), Some(64));
    assert_eq!(band_frame.contiguous_row_band(), Some((strip, 0..64)));
    let sub = PhysicalRect::new(12, 21, 3, 2).unwrap();
    let rows: Vec<_> = band_frame.row_ranges(sub).collect();
    assert_eq!(rows, vec![20..26, 36..42]);

    // Full-frame surface: single full-width dirty band NOT at y == 0 must return packed_len() == None.
    let screen = PhysicalRect::from_size(240, 240);
    let mid_band = PhysicalRect::new(0, 50, 240, 20).unwrap();
    let mid_regions = [mid_band];
    let full_frame = TransferFrame::new(ColorFormat::RGB565, screen, 480, &mid_regions);
    assert_eq!(
        full_frame.contiguous_range(mid_band),
        Some(50 * 480..70 * 480)
    );
    assert_eq!(full_frame.packed_len(), None);
    assert_eq!(
        full_frame.contiguous_row_band(),
        Some((mid_band, 50 * 480..70 * 480))
    );

    // Full-frame surface starting at y == 0 returns packed_len() == Some.
    let top_band = PhysicalRect::new(0, 0, 240, 10).unwrap();
    let top_regions = [top_band];
    let top_frame = TransferFrame::new(ColorFormat::RGB565, screen, 480, &top_regions);
    assert_eq!(top_frame.packed_len(), Some(10 * 480));

    // Multi-region bounding row band merges into a full-width slab.
    let r1 = PhysicalRect::new(10, 4, 20, 3).unwrap();
    let r2 = PhysicalRect::new(100, 8, 30, 5).unwrap();
    let multi = [r1, r2];
    let multi_frame = TransferFrame::new(ColorFormat::RGB565, screen, 480, &multi);
    assert_eq!(
        multi_frame.bounding_rect(),
        PhysicalRect::new(10, 4, 120, 9).unwrap()
    );
    assert_eq!(multi_frame.packed_len(), None);
    assert_eq!(
        multi_frame.contiguous_row_band(),
        Some((PhysicalRect::new(0, 4, 240, 9).unwrap(), 4 * 480..13 * 480))
    );

    // Padded stride rejects contiguous_range / packed_len / contiguous_row_band but supports row_ranges.
    let padded_regions = [PhysicalRect::new(0, 1, 4, 2).unwrap()];
    let padded = TransferFrame::new(
        ColorFormat::RGB565,
        PhysicalRect::from_size(4, 4),
        12,
        &padded_regions,
    );
    assert_eq!(padded.contiguous_range(padded_regions[0]), None);
    assert_eq!(padded.packed_len(), None);
    assert_eq!(padded.contiguous_row_band(), None);
    assert_eq!(
        padded.row_ranges(padded_regions[0]).collect::<Vec<_>>(),
        vec![12..20, 24..32]
    );

    // Malformed undersized stride and out-of-bounds rects fail closed.
    let full_8 = [PhysicalRect::from_size(8, 8)];
    let bad_stride = TransferFrame::new(
        ColorFormat::RGBA8888,
        PhysicalRect::from_size(8, 8),
        16,
        &full_8,
    );
    assert_eq!(
        bad_stride.contiguous_range(PhysicalRect::from_size(8, 8)),
        None
    );
    assert_eq!(
        bad_stride.row_ranges(PhysicalRect::from_size(8, 8)).count(),
        0
    );

    let oob = PhysicalRect::new(6, 0, 4, 4).unwrap();
    let oob_regions = [oob];
    let normal = TransferFrame::new(
        ColorFormat::RGB565,
        PhysicalRect::from_size(8, 8),
        16,
        &oob_regions,
    );
    assert_eq!(normal.contiguous_range(oob), None);
    assert_eq!(normal.contiguous_row_band(), None);
    assert_eq!(normal.row_ranges(oob).count(), 0);
    assert_eq!(normal.row_ranges(PhysicalRect::EMPTY).count(), 0);

    // Empty regions slice yields EMPTY and None.
    let empty_frame = TransferFrame::new(ColorFormat::RGB565, screen, 480, &[]);
    assert_eq!(empty_frame.bounding_rect(), PhysicalRect::EMPTY);
    assert_eq!(empty_frame.packed_len(), None);
    assert_eq!(empty_frame.contiguous_row_band(), None);

    // Exact usize::MAX boundary on the last row must not overflow on final step;
    // overflowing last-row end offset must yield 0 items.
    let br = PhysicalRect::from_size(2, 2);
    let col = [PhysicalRect::new(0, 0, 1, 2).unwrap()];
    let near_max_stride = usize::MAX - 4;
    let exact_frame = TransferFrame::new(ColorFormat::RGBA8888, br, near_max_stride, &col);
    let exact_rows: Vec<_> = exact_frame.row_ranges(col[0]).collect();
    assert_eq!(exact_rows, vec![0..4, near_max_stride..usize::MAX]);

    let overflow_frame = TransferFrame::new(ColorFormat::RGBA8888, br, usize::MAX, &col);
    assert_eq!(overflow_frame.row_ranges(col[0]).count(), 0);
}

#[test]
fn transport_ring_single_and_ping_pong_lifecycle_and_errors() {
    let area0 = PhysicalRect::new(0, 0, 4, 2).unwrap();
    let area1 = PhysicalRect::new(0, 2, 4, 2).unwrap();

    // N = 2 ping-pong: slot 0 in-flight while slot 1 is acquired and filled.
    let mut ring = TransportRing::new(
        [RawDmaBuf::new(32), RawDmaBuf::new(16)],
        MockTransport::default(),
    );
    assert_eq!(ring.capacity_bytes(), 16);

    {
        let slice = ring.acquire_band(0, area0, 16).unwrap();
        slice.fill(0xAA);
    }
    assert!(ring.has_checked_out());
    // Re-entrant acquire fails with InvalidScope.
    assert_eq!(
        ring.acquire_band(1, area1, 16).unwrap_err(),
        RenderError::InvalidScope
    );
    // Out-of-bounds slot and mismatched area fail without losing CheckedOut.
    let r0 = [area0];
    let f0 = TransferFrame::new(ColorFormat::RGB565, area0, 8, &r0);
    assert_eq!(
        ring.submit(2, Some(area0), f0),
        Err(RenderError::InvalidScope)
    );
    assert_eq!(
        ring.submit(0, Some(area1), f0),
        Err(RenderError::InvalidScope)
    );
    assert!(ring.has_checked_out());

    // Submit slot 0 -> now InFlight.
    ring.submit(0, Some(area0), f0).unwrap();
    assert!(!ring.has_checked_out());
    assert!(ring.has_active_transfer());
    assert_eq!(ring.transport().waits, 0);

    // Acquire slot 1 while slot 0 is still InFlight (zero wait!).
    {
        let slice = ring.acquire_band(1, area1, 16).unwrap();
        slice.fill(0xBB);
    }
    assert_eq!(ring.transport().waits, 0);

    // Submitting slot 1 drains slot 0 first, then starts slot 1.
    let r1 = [area1];
    let f1 = TransferFrame::new(ColorFormat::RGB565, area1, 8, &r1);
    ring.submit(1, Some(area1), f1).unwrap();
    assert_eq!(ring.transport().waits, 1);
    assert!(ring.has_active_transfer());

    // Non-blocking poll_done returns Ok(false) when is_done() == false.
    assert_eq!(ring.poll_done(), Ok(false));
    assert!(ring.has_active_transfer());

    // Drop drains the active transfer cleanly.
    drop(ring);
}

#[test]
fn transport_ring_handles_start_wait_errors_shrinking_buf_and_poll_done() {
    let area = PhysicalRect::from_size(4, 2);
    let regions = [area];
    let frame = TransferFrame::new(ColorFormat::RGB565, area, 8, &regions);

    // N = 1 start failure restores Ready(buf).
    let mut ring = TransportRing::new(
        [RawDmaBuf::new(16)],
        MockTransport {
            fail_next_start: Some(RenderError::BackendFailure),
            ..MockTransport::default()
        },
    );
    ring.begin_slot(0, 16).unwrap();
    assert_eq!(
        ring.submit(0, None, frame),
        Err(RenderError::BackendFailure)
    );
    assert!(!ring.has_checked_out());
    assert!(!ring.has_active_transfer());
    // Can immediately begin again because buf was returned to Ready.
    ring.begin_slot(0, 16).unwrap();
    ring.release_checked_out(0);
    assert!(!ring.has_checked_out());

    // poll_done retires completed transfer when is_done() returns true.
    ring.transport.mark_done_immediately = true;
    ring.begin_slot(0, 16).unwrap();
    ring.submit(0, None, frame).unwrap();
    assert_eq!(ring.poll_done(), Ok(true));
    assert!(!ring.has_active_transfer());
    assert_eq!(ring.transport().waits, 1);

    // Wait failure + slot_slice_mut returns recovered slice alongside drain error.
    ring.transport.mark_done_immediately = false;
    ring.transport.fail_next_wait = Some(RenderError::SurfaceUnavailable);
    ring.begin_slot(0, 16).unwrap();
    ring.submit(0, None, frame).unwrap();
    let (slice, drain_err) = ring.slot_slice_mut(0, 16).unwrap();
    assert_eq!(slice.len(), 16);
    assert_eq!(drain_err, Some(RenderError::SurfaceUnavailable));

    // Shrinking buffer returned from wait is caught after drain without panicking.
    ring.transport.shrink_next_wait = Some(4);
    ring.begin_slot(0, 16).unwrap();
    ring.submit(0, None, frame).unwrap();
    assert_eq!(
        ring.slot_slice_mut(0, 16).unwrap_err(),
        RenderError::InvalidGeometry
    );
}

#[test]
fn transport_ring_submit_recovers_checked_out_when_previous_drain_fails() {
    let area0 = PhysicalRect::new(0, 0, 4, 2).unwrap();
    let area1 = PhysicalRect::new(0, 2, 4, 2).unwrap();
    let r0 = [area0];
    let r1 = [area1];
    let f0 = TransferFrame::new(ColorFormat::RGB565, area0, 8, &r0);
    let f1 = TransferFrame::new(ColorFormat::RGB565, area1, 8, &r1);

    let mut ring = TransportRing::new(
        [RawDmaBuf::new(16), RawDmaBuf::new(16)],
        MockTransport {
            fail_next_wait: Some(RenderError::BackendFailure),
            ..MockTransport::default()
        },
    );
    ring.acquire_band(0, area0, 16).unwrap();
    ring.submit(0, Some(area0), f0).unwrap();
    ring.acquire_band(1, area1, 16).unwrap();
    // Submitting slot 1 drains slot 0 (which fails) and must release slot 1 back to Ready.
    assert_eq!(
        ring.submit(1, Some(area1), f1),
        Err(RenderError::BackendFailure)
    );
    assert!(!ring.has_checked_out());
    assert!(!ring.has_active_transfer());
    // Both slots are usable again.
    ring.acquire_band(0, area0, 16).unwrap();
    ring.release_checked_out(0);
    ring.acquire_band(1, area1, 16).unwrap();
    ring.release_checked_out(1);
}

#[cfg(feature = "std")]
#[test]
fn transport_ring_wait_panic_leaves_slot_vacant_and_fails_closed() {
    let area = PhysicalRect::from_size(4, 2);
    let regions = [area];
    let frame = TransferFrame::new(ColorFormat::RGB565, area, 8, &regions);
    let mut ring = TransportRing::new(
        [RawDmaBuf::new(16)],
        MockTransport {
            panic_next_wait: true,
            ..MockTransport::default()
        },
    );
    ring.begin_slot(0, 16).unwrap();
    ring.submit(0, None, frame).unwrap();

    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = ring.drain_active();
    }));
    assert!(panicked.is_err());
    assert!(!ring.has_active_transfer());
    assert_eq!(ring.begin_slot(0, 16), Err(RenderError::BackendFailure));
    assert_eq!(
        ring.slot_slice_mut(0, 16).unwrap_err(),
        RenderError::BackendFailure
    );
    assert_eq!(
        ring.acquire_band(0, area, 16).unwrap_err(),
        RenderError::BackendFailure
    );
}

#[cfg(feature = "std")]
#[test]
fn transport_ring_multithreaded_dma_handoff_has_no_aliasing() {
    use std::thread::{self, JoinHandle};

    struct ThreadedDma {
        checksums: Vec<u32>,
    }

    impl PixelTransport<RawDmaBuf> for ThreadedDma {
        type Transfer = JoinHandle<(RawDmaBuf, u32)>;

        fn buffer_slice(buf: &RawDmaBuf) -> &[u8] {
            &buf.data
        }

        fn buffer_slice_mut(buf: &mut RawDmaBuf) -> &mut [u8] {
            &mut buf.data
        }

        fn start(
            &mut self,
            buf: RawDmaBuf,
            frame: TransferFrame<'_>,
        ) -> Result<Self::Transfer, (RawDmaBuf, RenderError)> {
            let len = frame.packed_len().unwrap_or(buf.data.len());
            Ok(thread::spawn(move || {
                let sum: u32 = buf.data[..len].iter().map(|&b| u32::from(b)).sum();
                (buf, sum)
            }))
        }

        fn wait(
            &mut self,
            transfer: Self::Transfer,
        ) -> Result<RawDmaBuf, (RawDmaBuf, RenderError)> {
            let (buf, sum) = transfer.join().expect("worker thread completed");
            self.checksums.push(sum);
            Ok(buf)
        }
    }

    let mut ring = TransportRing::new(
        [RawDmaBuf::new(16), RawDmaBuf::new(16)],
        ThreadedDma {
            checksums: Vec::new(),
        },
    );
    for step in 0..4u8 {
        let slot = usize::from(step % 2);
        let area = PhysicalRect::new(0, u16::from(step) * 2, 4, 2).unwrap();
        {
            let pixels = ring.acquire_band(slot, area, 16).unwrap();
            pixels.fill(step + 1);
        }
        let regions = [area];
        let frame = TransferFrame::new(ColorFormat::RGB565, area, 8, &regions);
        ring.submit(slot, Some(area), frame).unwrap();
    }
    ring.drain_active().unwrap();
    assert_eq!(ring.transport().checksums, vec![16, 32, 48, 64]);
}
