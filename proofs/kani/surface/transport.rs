use super::{PixelTransport, RingSlot, TransferFrame, TransportRing};
use crate::render::RenderError;
use crate::render::texture::ColorFormat;
use crate::types::PhysicalRect;

fn any_format() -> ColorFormat {
    match kani::any::<u8>() % 5 {
        0 => ColorFormat::RGB565,
        1 => ColorFormat::RGB565Swapped,
        2 => ColorFormat::RGB888,
        3 => ColorFormat::RGBA8888,
        _ => ColorFormat::BGRA8888,
    }
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_transfer_frame_ranges_in_bounds_and_no_overflow() {
    let format = any_format();
    let bx: u16 = kani::any();
    let by: u16 = kani::any();
    let bw: u16 = kani::any();
    let bh: u16 = kani::any();
    kani::assume(bw <= 64 && bh <= 4);
    let Some(buffer_rect) = PhysicalRect::new(bx, by, bw, bh) else {
        return;
    };

    let rx: u16 = kani::any();
    let ry: u16 = kani::any();
    let rw: u16 = kani::any();
    let rh: u16 = kani::any();
    kani::assume(rw <= 64 && rh <= 4);
    let Some(rect) = PhysicalRect::new(rx, ry, rw, rh) else {
        return;
    };

    let bpp = format.bytes_per_pixel();
    let min_stride = usize::from(bw) * bpp;
    let stride_bytes: usize = match kani::any::<u8>() % 4 {
        0 => min_stride,
        1 => min_stride.saturating_add(4),
        2 => min_stride.saturating_sub(1),
        _ => usize::MAX,
    };

    let regions = [rect];
    let frame = TransferFrame::new(format, buffer_rect, stride_bytes, &regions);
    let total_buf = usize::from(bh).checked_mul(stride_bytes);

    if let Some(range) = frame.contiguous_range(rect) {
        assert!(range.start < range.end);
        assert_eq!(stride_bytes, min_stride);
        assert_eq!(rect.x(), buffer_rect.x());
        assert_eq!(rect.width(), buffer_rect.width());
        if let Some(limit) = total_buf {
            assert!(range.end <= limit);
        }
    }

    if let Some(len) = frame.packed_len() {
        assert!(len > 0);
        if let Some(limit) = total_buf {
            assert!(len <= limit);
        }
    }

    if let Some((slab, range)) = frame.contiguous_row_band() {
        assert!(!slab.is_empty());
        assert!(range.start < range.end);
        assert_eq!(slab.x(), buffer_rect.x());
        assert_eq!(slab.width(), buffer_rect.width());
        if let Some(limit) = total_buf {
            assert!(range.end <= limit);
        }
    }

    let mut row_count = 0usize;
    let mut prev_end = 0usize;
    for row in frame.row_ranges(rect) {
        assert!(row.start < row.end);
        assert_eq!(row.end - row.start, usize::from(rect.width()) * bpp);
        if row_count > 0 {
            assert!(row.start >= prev_end);
        }
        if let Some(limit) = total_buf {
            assert!(row.end <= limit);
        }
        prev_end = row.end;
        row_count += 1;
    }
    if row_count > 0 {
        assert_eq!(row_count, usize::from(rect.height()));
    }
}

struct SymbolicTransport {
    fail_start: bool,
    fail_wait: bool,
}

impl PixelTransport<[u8; 16]> for SymbolicTransport {
    type Transfer = [u8; 16];

    fn buffer_slice(buf: &[u8; 16]) -> &[u8] {
        buf
    }

    fn buffer_slice_mut(buf: &mut [u8; 16]) -> &mut [u8] {
        buf
    }

    fn start(
        &mut self,
        buf: [u8; 16],
        _frame: TransferFrame<'_>,
    ) -> Result<Self::Transfer, ([u8; 16], RenderError)> {
        if self.fail_start {
            Err((buf, RenderError::BackendFailure))
        } else {
            Ok(buf)
        }
    }

    fn wait(&mut self, transfer: Self::Transfer) -> Result<[u8; 16], ([u8; 16], RenderError)> {
        if self.fail_wait {
            Err((transfer, RenderError::BackendFailure))
        } else {
            Ok(transfer)
        }
    }
}

fn assert_ring_invariants(ring: &TransportRing<[u8; 16], SymbolicTransport, 2>) {
    let mut ready = 0usize;
    let mut checked_out = 0usize;
    let mut in_flight = 0usize;
    let mut in_flight_idx = None;
    for (i, slot) in ring.slots.iter().enumerate() {
        match slot {
            RingSlot::Ready(_) => ready += 1,
            RingSlot::CheckedOut { .. } => checked_out += 1,
            RingSlot::InFlight => {
                in_flight += 1;
                in_flight_idx = Some(i as u8);
            }
            RingSlot::Vacant => panic!("ring slot leaked in Vacant state"),
        }
    }
    assert!(checked_out <= 1, "at most one slot may be checked out");
    assert!(in_flight <= 1, "at most one transfer may be in flight");
    assert_eq!(
        ready + checked_out + in_flight,
        2,
        "buffers must be conserved"
    );
    match &ring.active_transfer {
        Some((idx, _)) => {
            assert_eq!(in_flight, 1);
            assert_eq!(Some(*idx), in_flight_idx);
        }
        None => assert_eq!(in_flight, 0),
    }
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_transport_ring_slot_state_machine_invariants() {
    let mut ring = TransportRing::new(
        [[0u8; 16], [0u8; 16]],
        SymbolicTransport {
            fail_start: false,
            fail_wait: false,
        },
    );
    let area = PhysicalRect::new(0, 0, 4, 2).unwrap();
    let regions = [area];
    let frame = TransferFrame::new(ColorFormat::RGB565, area, 8, &regions);

    for _ in 0..4 {
        ring.transport.fail_start = kani::any();
        ring.transport.fail_wait = kani::any();
        let slot: usize = usize::from(kani::any::<u8>() % 2);
        match kani::any::<u8>() % 6 {
            0 => {
                let _ = ring.acquire_band(slot, area, 16);
            }
            1 => {
                let _ = ring.begin_slot(slot, 16);
            }
            2 => {
                let expected = if kani::any::<bool>() {
                    Some(area)
                } else {
                    None
                };
                let _ = ring.submit(slot, expected, frame);
            }
            3 => {
                ring.release_checked_out(slot);
            }
            4 => {
                let _ = ring.drain_active();
            }
            _ => {
                let _ = ring.abort_and_drain();
            }
        }
        assert_ring_invariants(&ring);
    }

    let _ = ring.abort_and_drain();
    assert_ring_invariants(&ring);
    assert!(!ring.has_checked_out());
    assert!(!ring.has_active_transfer());
}
