use super::*;
use crate::app::App;
use crate::render::{RenderFeature, SwQuality, SwRasterizer};
use crate::types::Color;
use alloc::vec;
use alloc::vec::Vec;

struct RecordingBandTransport {
    strips: Vec<(PhysicalRect, Vec<u8>)>,
    waits: usize,
    fail_start: Option<RenderError>,
    fail_wait: Option<RenderError>,
}

impl RecordingBandTransport {
    fn new() -> Self {
        Self {
            strips: Vec::new(),
            waits: 0,
            fail_start: None,
            fail_wait: None,
        }
    }
}

struct PendingStrip {
    buf: Vec<u8>,
    fail_wait: Option<RenderError>,
}

impl PixelTransport<Vec<u8>> for RecordingBandTransport {
    type Transfer = PendingStrip;

    fn buffer_slice(buf: &Vec<u8>) -> &[u8] {
        buf
    }

    fn buffer_slice_mut(buf: &mut Vec<u8>) -> &mut [u8] {
        buf
    }

    fn start(
        &mut self,
        buf: Vec<u8>,
        frame: TransferFrame<'_>,
    ) -> Result<Self::Transfer, (Vec<u8>, RenderError)> {
        if let Some(err) = self.fail_start.take() {
            return Err((buf, err));
        }
        let len = frame.packed_len().expect("band transfer is tightly packed");
        self.strips.push((frame.buffer_rect, buf[..len].to_vec()));
        Ok(PendingStrip {
            buf,
            fail_wait: self.fail_wait.take(),
        })
    }

    fn wait(&mut self, tx: Self::Transfer) -> Result<Vec<u8>, (Vec<u8>, RenderError)> {
        self.waits += 1;
        if let Some(err) = tx.fail_wait {
            return Err((tx.buf, err));
        }
        Ok(tx.buf)
    }
}

#[test]
fn single_band_validates_dimensions_capacity_and_packed_callback() {
    let mut small = [0u8; 1];
    assert_eq!(
        BandSurface::single(&mut small[..], 0, 16, ColorFormat::RGB565, |_, _| {})
            .build()
            .err(),
        Some(FramebufError::ZeroDimensions)
    );
    assert_eq!(
        BandSurface::single(&mut small[..], 16, 16, ColorFormat::RGB565, |_, _| {})
            .build()
            .err(),
        Some(FramebufError::BufferTooSmall {
            required: 2,
            actual: 1,
        })
    );

    let mut strip = [0u8; 8 * 2 * 2];
    let received: core::cell::RefCell<Vec<(PhysicalRect, Vec<u8>)>> =
        core::cell::RefCell::new(Vec::new());
    let mut surface =
        BandSurface::single(&mut strip[..], 8, 6, ColorFormat::RGB565, |bytes, area| {
            received.borrow_mut().push((area, bytes.to_vec()));
        })
        .redraw_strategy(RedrawStrategy::BoundingBox)
        .headless(true)
        .build()
        .unwrap();

    assert_eq!(surface.band_capacity_pixels(), 16);
    assert_eq!(surface.persistence(), BackbufferPersistence::Persistent);
    assert_eq!(surface.redraw_strategy(), RedrawStrategy::BoundingBox);
    assert!(surface.host_capabilities().headless);
    assert_eq!(
        surface.flush(PhysicalRect::from_size(8, 2)),
        Err(RenderError::InvalidScope)
    );

    // Out-of-bounds, empty, and oversized requests fail BEFORE checking out.
    assert_eq!(
        surface.acquire_band(PhysicalRect::EMPTY).err(),
        Some(RenderError::InvalidGeometry)
    );
    assert_eq!(
        surface
            .acquire_band(PhysicalRect::new(4, 0, 5, 1).unwrap())
            .err(),
        Some(RenderError::InvalidGeometry)
    );
    assert_eq!(
        surface
            .acquire_band(PhysicalRect::new(0, 0, 8, 3).unwrap())
            .err(),
        Some(RenderError::InvalidGeometry)
    );

    // Valid checkout after rejected geometry checks still works cleanly.
    let area = PhysicalRect::new(0, 2, 8, 2).unwrap();
    let slot = {
        let band = surface.acquire_band(area).unwrap();
        assert_eq!(band.area, area);
        let slot = band.slot;
        band.into_pixels_mut().fill(0x5A);
        slot
    };
    assert_eq!(slot, 0);
    // Re-entrant acquire and dangling end_flush fail with InvalidScope.
    assert_eq!(
        surface.acquire_band(area).err(),
        Some(RenderError::InvalidScope)
    );
    assert_eq!(surface.end_flush(), Err(RenderError::InvalidScope));
    // Mismatched slot/area fail without dropping checkout.
    assert_eq!(surface.submit_band(1, area), Err(RenderError::InvalidScope));
    assert_eq!(
        surface.submit_band(0, PhysicalRect::from_size(8, 2)),
        Err(RenderError::InvalidScope)
    );
    surface.submit_band(0, area).unwrap();
    surface.end_flush().unwrap();
    {
        let log = received.borrow();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].0, area);
        assert_eq!(log[0].1.len(), 32);
        assert!(log[0].1.iter().all(|&b| b == 0x5A));
    }

    // abort_flush clears dangling checkout.
    let _ = surface.acquire_band(area).unwrap();
    surface.abort_flush();
    surface.end_flush().unwrap();
}

#[test]
fn single_band_try_flush_propagates_errors() {
    let mut strip = [0u8; 8 * 2 * 4];
    let mut surface = BandSurface::single(&mut strip[..], 8, 4, ColorFormat::RGBA8888, |_, _| {})
        .try_flush(|_, _| Err(RenderError::BackendFailure))
        .build()
        .unwrap();
    let area = PhysicalRect::from_size(8, 2);
    let slot = surface.acquire_band(area).unwrap().slot;
    assert_eq!(
        surface.submit_band(slot, area),
        Err(RenderError::BackendFailure)
    );
    // checked_out was cleared before invoking the callback so the surface stays usable.
    surface.end_flush().unwrap();
}

#[test]
fn dma_band_with_transport_and_ping_pong_lifecycle() {
    // N = 1
    let mut single_dma = BandSurface::with_transport(
        vec![0u8; 32],
        8,
        4,
        ColorFormat::RGB565,
        RecordingBandTransport::new(),
    )
    .build()
    .unwrap();
    assert_eq!(single_dma.band_capacity_pixels(), 16);
    assert_eq!(
        single_dma.flush(PhysicalRect::from_size(8, 2)),
        Err(RenderError::InvalidScope)
    );
    let a0 = PhysicalRect::new(0, 0, 8, 2).unwrap();
    let a1 = PhysicalRect::new(0, 2, 8, 2).unwrap();
    single_dma.begin_flush().unwrap();
    let s0 = single_dma.acquire_band(a0).unwrap().slot;
    single_dma.submit_band(s0, a0).unwrap();
    let s1 = single_dma.acquire_band(a1).unwrap().slot;
    single_dma.submit_band(s1, a1).unwrap();
    single_dma.end_flush().unwrap();
    assert_eq!(single_dma.transport().strips.len(), 2);
    assert_eq!(single_dma.transport().waits, 2);
    single_dma.wait_idle().unwrap();

    // N = 2 ping-pong alternates slots 0 and 1, does not advance on submit error,
    // drains synchronously on end_flush, and resets next_slot = 0 on abort_flush.
    let mut pp = BandSurface::ping_pong(
        vec![0u8; 64],
        vec![0u8; 32],
        8,
        4,
        ColorFormat::RGB565,
        RecordingBandTransport::new(),
    )
    .build()
    .unwrap();
    assert_eq!(pp.band_capacity_pixels(), 16);

    pp.begin_flush().unwrap();
    let slot0 = {
        let b = pp.acquire_band(a0).unwrap();
        let s = b.slot;
        b.into_pixels_mut().fill(1);
        s
    };
    assert_eq!(slot0, 0);
    pp.submit_band(slot0, a0).unwrap();
    let slot1 = {
        let b = pp.acquire_band(a1).unwrap();
        let s = b.slot;
        b.into_pixels_mut().fill(2);
        s
    };
    assert_eq!(slot1, 1);
    pp.submit_band(slot1, a1).unwrap();
    pp.end_flush().unwrap();
    assert_eq!(pp.transport().strips.len(), 2);
    assert_eq!(pp.transport().waits, 2);

    // Error on submit_band must NOT advance next_slot.
    pp.storage.ring.transport_mut().fail_start = Some(RenderError::BackendFailure);
    pp.begin_flush().unwrap();
    let slot_a = pp.acquire_band(a0).unwrap().slot;
    assert_eq!(slot_a, 0);
    assert_eq!(pp.submit_band(slot_a, a0), Err(RenderError::BackendFailure));
    let slot_retry = pp.acquire_band(a0).unwrap().slot;
    assert_eq!(slot_retry, 0);
    pp.abort_flush();
    assert_eq!(pp.storage.next_slot, 0);

    // end_flush propagates drain error from last strip.
    pp.storage.ring.transport_mut().fail_wait = Some(RenderError::SurfaceUnavailable);
    pp.begin_flush().unwrap();
    let s = pp.acquire_band(a0).unwrap().slot;
    pp.submit_band(s, a0).unwrap();
    assert_eq!(pp.end_flush(), Err(RenderError::SurfaceUnavailable));
}

#[test]
fn band_surface_integrates_with_app_builder_render_and_snapshot_fail_closed() {
    let transport = RecordingBandTransport::new();
    let surface = BandSurface::ping_pong(
        vec![0u8; 16 * 4 * 4],
        vec![0u8; 16 * 4 * 4],
        16,
        12,
        ColorFormat::RGBA8888,
        transport,
    )
    .build()
    .unwrap();
    // Order equivalence: .sw_quality(CRISP).affine() == .affine().sw_quality(CRISP)
    let mut app_a = App::builder(surface)
        .manual_clock()
        .sw_quality(SwQuality::CRISP)
        .affine()
        .build();
    assert_eq!(app_a.factory.quality(), SwQuality::CRISP);
    assert!(!app_a.factory.rasterizer().supports_projective());

    let surface_b = BandSurface::with_transport(
        vec![0u8; 16 * 4 * 4],
        16,
        12,
        ColorFormat::RGBA8888,
        RecordingBandTransport::new(),
    )
    .build()
    .unwrap();
    let app_b = App::builder(surface_b)
        .manual_clock()
        .affine()
        .sw_quality(SwQuality::CRISP)
        .build();
    assert_eq!(app_b.factory.quality(), SwQuality::CRISP);
    assert!(!app_b.factory.rasterizer().supports_projective());

    let surface_c = BandSurface::with_transport(
        vec![0u8; 16 * 4 * 4],
        16,
        12,
        ColorFormat::RGBA8888,
        RecordingBandTransport::new(),
    )
    .build()
    .unwrap();
    let app_c = App::builder(surface_c)
        .manual_clock()
        .rasterizer(SwRasterizer::AFFINE.with_quality(SwQuality::FAST))
        .build();
    assert_eq!(app_c.factory.quality(), SwQuality::FAST);
    assert!(!app_c.factory.rasterizer().supports_projective());

    // Snapshot with no root returns Ok(None) BEFORE checking supports_snapshot().
    assert!(app_a.snapshot().unwrap().is_none());

    // With a root, render() succeeds across 3 strips (12 / 4) and snapshot() fails closed.
    app_a.spawn_root().bg_color(Color::rgb(12, 34, 56)).id();
    assert_eq!(
        app_a.snapshot().err(),
        Some(RenderError::Unsupported(RenderFeature::Readback))
    );
    app_a.render().unwrap();
    assert_eq!(app_a.backend.transport().strips.len(), 3);
    for (_, bytes) in &app_a.backend.transport().strips {
        for px in bytes.chunks_exact(4) {
            assert_eq!(px, &[12, 34, 56, 255]);
        }
    }
}
