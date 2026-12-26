use super::*;
use mirui::types::PhysicalRect;

#[test]
fn surface_tracks_dirty_rects_and_hashes_deterministically() {
    let mut surface = BenchSurface::for_profile(BenchProfile::Compact);
    assert_eq!(surface.physical_size(), (128, 128));
    assert_eq!(surface.pixels().len(), 128 * 128 * 2);

    let hash_zero = surface.hash_framebuffer();
    surface.begin_flush().unwrap();
    surface
        .flush(PhysicalRect::new(8, 12, 24, 16).unwrap())
        .unwrap();
    surface
        .flush(PhysicalRect::new(40, 4, 10, 20).unwrap())
        .unwrap();
    surface.end_flush().unwrap();

    assert_eq!(surface.last_frame().rect_count, 2);
    assert_eq!(surface.last_frame().dirty_pixels, 24 * 16 + 10 * 20);
    assert_eq!(surface.total_dirty_pixels(), 24 * 16 + 10 * 20);
    assert_eq!(surface.total_flushed_frames(), 1);

    // Mutate one pixel and verify FNV-64 hash changes and RGBA8888 export has right length.
    {
        let mut fb = surface.framebuffer();
        fb.pixels_mut()
            .unwrap()
            .set_pixel(0, 0, &mirui::types::Color::rgb(255, 128, 64));
    }
    assert_ne!(surface.hash_framebuffer(), hash_zero);
    assert_eq!(surface.copy_rgba8888().len(), 128 * 128 * 4);
}

#[test]
fn banded_surface_with_accelerator_matches_full_framebuffer_zero_lsb() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use mirui::prelude::*;
    use mirui::render::texture::ColorFormat;
    use mirui::surface::band::BandSurface;
    use mirui::surface::framebuf::FramebufSurface;
    use mirui::types::{Color, Dimension, Rect};
    use mirui_macros::ui;

    struct CountingAccel;
    static FILL_CALLS: AtomicUsize = AtomicUsize::new(0);
    static BLEND_CALLS: AtomicUsize = AtomicUsize::new(0);
    static BLIT_CALLS: AtomicUsize = AtomicUsize::new(0);

    impl PixelKernelAccelerator for CountingAccel {
        fn name(&self) -> &'static str {
            "counting-test"
        }

        fn fill_solid_rgb565(&self, dst: &mut [u16], pixel: u16) {
            FILL_CALLS.fetch_add(1, Ordering::Relaxed);
            dst.fill(pixel);
        }

        fn copy_blit_rgb565(&self, dst: &mut [u16], src: &[u16]) {
            BLIT_CALLS.fetch_add(1, Ordering::Relaxed);
            dst.copy_from_slice(src);
        }

        fn blend_const_alpha_rgb565(&self, _dst: &mut [u16], _src: &[u16], _alpha: u8) {}
        fn blend_coverage_4bit_rgb565(&self, _dst: &mut [u16], _cov: &[u8], _fg_pixel: u16) {}

        fn blend_solid_rgb565(&self, dst: &mut [u16], fg_pixel: u16, alpha: u8) -> bool {
            BLEND_CALLS.fetch_add(1, Ordering::Relaxed);
            let fg_be = u16::from_be_bytes(fg_pixel.to_ne_bytes());
            let fr = (fg_be >> 11) & 0x1F;
            let fg = (fg_be >> 5) & 0x3F;
            let fb = fg_be & 0x1F;
            let a5 = ((u32::from(alpha) + 4) >> 3).min(32);
            let inv = 32 - a5;
            for px in dst.iter_mut() {
                let d_be = u16::from_be_bytes(px.to_ne_bytes());
                let dr = (d_be >> 11) & 0x1F;
                let dg = (d_be >> 5) & 0x3F;
                let db = d_be & 0x1F;
                let r = ((u32::from(fr) * a5 + u32::from(dr) * inv + 16) >> 5) as u16;
                let g = ((u32::from(fg) * a5 + u32::from(dg) * inv + 16) >> 5) as u16;
                let b = ((u32::from(fb) * a5 + u32::from(db) * inv + 16) >> 5) as u16;
                let out = (r << 11) | (g << 5) | b;
                *px = u16::from_ne_bytes(out.to_be_bytes());
            }
            true
        }
    }

    static ACCEL: CountingAccel = CountingAccel;

    let raw_tex = crate::assets::BenchTextures::load().radar_rgb565;
    let mut owned = Texture::owned(64, 64, ColorFormat::RGB565Swapped).unwrap();
    owned
        .pixels_mut()
        .unwrap()
        .bytes_mut()
        .copy_from_slice(raw_tex.read_pixels().unwrap().bytes());
    let aligned_tex = mirui::core::cache::Handle::new(owned);
    let tex_full = aligned_tex.clone();
    let tex_band = aligned_tex;

    fn build_scene<B: Surface, F: RendererFactory<B>>(
        app: &mut mirui::app::App<B, F>,
        tex: mirui::core::cache::Handle<Texture<'static>>,
    ) {
        let root = app.spawn_root().bg_color(Color::rgb(12, 16, 24)).id();
        app.compose(root, move |cx| {
            ui! {
                Column (grow: 1.0, padding: mirui::ui::layout::Padding::px(4), gap: 4, bg_color: Color::rgb(12, 16, 24)) {
                    Row (width: Dimension::px(110), height: Dimension::px(18), bg_color: Color::rgb(40, 120, 220)) {}
                    Row (width: Dimension::px(110), height: Dimension::px(18), bg_color: Color::rgba(220, 80, 40, 140)) {}
                    Image (src: tex.clone(), width: Dimension::px(64), height: Dimension::px(64))
                }
            }
        });
    }

    // 1. Reference: full framebuffer without accelerator (pure SwRenderer CRISP)
    let fb_ref = FramebufSurface::builder(128, 128, noop_bench_flush as NoopBenchFlush)
        .format(ColorFormat::RGB565Swapped)
        .headless(true)
        .build();
    let mut app_ref = mirui::app::App::builder(BenchSurface::wrap(fb_ref, false))
        .manual_clock()
        .renderer(BenchRendererFactory::affine(None).with_quality(SwQuality::CRISP))
        .build();
    build_scene(&mut app_ref, tex_full);
    app_ref.try_step().unwrap();
    let expected = app_ref.backend.pixels().to_vec();

    // 2. Banded surface (16-row strips -> 8 strips covering non-zero target_origin) WITH accelerator
    FILL_CALLS.store(0, Ordering::Relaxed);
    BLEND_CALLS.store(0, Ordering::Relaxed);
    BLIT_CALLS.store(0, Ordering::Relaxed);

    let stitched = Rc::new(core::cell::RefCell::new(vec![0u8; 128 * 128 * 2]));
    let stitched_cb = Rc::clone(&stitched);
    let band_surface = BandSurface::single(
        vec![0u8; 128 * 16 * 2],
        128,
        128,
        ColorFormat::RGB565Swapped,
        move |bytes: &[u8], area: PhysicalRect| {
            let mut dst = stitched_cb.borrow_mut();
            let row_bytes = usize::from(area.width()) * 2;
            for r in 0..usize::from(area.height()) {
                let sy = r * row_bytes;
                let dy = (usize::from(area.y()) + r) * 128 * 2 + usize::from(area.x()) * 2;
                dst[dy..dy + row_bytes].copy_from_slice(&bytes[sy..sy + row_bytes]);
            }
        },
    )
    .headless(true)
    .build()
    .unwrap();

    struct BandAdapter<S>(S);
    impl<S: mirui::surface::Surface> mirui::surface::Surface for BandAdapter<S> {
        fn display_info(&self) -> DisplayInfo {
            self.0.display_info()
        }
        fn physical_size(&self) -> (u32, u32) {
            self.0.physical_size()
        }
        fn begin_flush(&mut self) -> Result<(), RenderError> {
            self.0.begin_flush()
        }
        fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
            self.0.flush(area)
        }
        fn end_flush(&mut self) -> Result<(), RenderError> {
            self.0.end_flush()
        }
        fn abort_flush(&mut self) {
            self.0.abort_flush()
        }
        fn frame_end(&mut self) -> Result<(), RenderError> {
            self.0.frame_end()
        }
        fn poll_event(&mut self) -> Option<InputEvent> {
            self.0.poll_event()
        }
        fn persistence(&self) -> BackbufferPersistence {
            self.0.persistence()
        }
        fn redraw_strategy(&self) -> RedrawStrategy {
            self.0.redraw_strategy()
        }
        fn host_capabilities(&self) -> HostCapabilities {
            self.0.host_capabilities()
        }
    }
    impl<S: mirui::surface::Surface> FramebufferAccess for BandAdapter<S> {
        fn framebuffer(&mut self) -> Texture<'_> {
            unreachable!("band mode")
        }
    }
    impl<S: BandAccess> BandAccess for BandAdapter<S> {
        fn band_capacity_pixels(&self) -> usize {
            self.0.band_capacity_pixels()
        }
        fn acquire_band(&mut self, area: PhysicalRect) -> Result<BandBuffer<'_>, RenderError> {
            self.0.acquire_band(area)
        }
        fn submit_band(&mut self, slot: usize, area: PhysicalRect) -> Result<(), RenderError> {
            self.0.submit_band(slot, area)
        }
    }

    let mut app_band = mirui::app::App::builder(BandAdapter(band_surface))
        .manual_clock()
        .renderer(
            BenchRendererFactory::affine(Some(&ACCEL))
                .with_quality(SwQuality::CRISP)
                .with_band_mode(true),
        )
        .build();
    build_scene(&mut app_band, tex_band);
    app_band.try_step().unwrap();

    assert!(
        FILL_CALLS.load(Ordering::Relaxed) > 0,
        "accelerator fill must fire on band strips"
    );
    assert!(
        BLEND_CALLS.load(Ordering::Relaxed) > 0,
        "accelerator blend must fire on band strips"
    );
    assert!(
        BLIT_CALLS.load(Ordering::Relaxed) > 0,
        "accelerator blit must fire on band strips"
    );
    let _ = Rect::new(0, 0, 0, 0);
    assert_eq!(
        stitched.borrow().as_slice(),
        expected.as_slice(),
        "0-LSB parity required across band strips with accelerator"
    );
}

#[test]
fn run_config_banded_and_simple_text_engine_execute_cleanly() {
    let cfg = crate::runner::RunConfig::for_profile(BenchProfile::Compact)
        .with_frames(1, 3, 1)
        .with_quality(SwQuality::CRISP)
        .with_font_mode(crate::assets::BenchFontMode::MultiStrikeA4)
        .with_text_engine(mirui::text::TextEngine::SIMPLE)
        .with_band_height(Some(16));
    let out = crate::run_benchmark("cap_text_layout", cfg, false, None, None).unwrap();
    assert_ne!(out.report.fb_hash, 0);
    assert!(out.report.dirty.avg_dirty_px > 0.0);
    let scene = crate::run_benchmark("scene_orbit_cockpit", cfg, false, None, None).unwrap();
    assert_ne!(scene.report.fb_hash, 0);
}

#[test]
fn accelerated_rgb565_solid_fill_and_blend_stay_sound_under_miri() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use mirui::render::command::DrawCommand;
    use mirui::render::renderer::{DrawRequest, Renderer};
    use mirui::render::texture::{ColorFormat, Texture};
    use mirui::types::{Color, Fixed, Rect, Transform, Viewport};

    struct PartialDeclineAccel;
    static BLEND_ROWS: AtomicUsize = AtomicUsize::new(0);

    impl PixelKernelAccelerator for PartialDeclineAccel {
        fn name(&self) -> &'static str {
            "miri-partial-decline"
        }

        fn fill_solid_rgb565(&self, dst: &mut [u16], pixel: u16) {
            dst.fill(pixel);
        }

        fn copy_blit_rgb565(&self, dst: &mut [u16], src: &[u16]) {
            dst.copy_from_slice(src);
        }

        fn blend_const_alpha_rgb565(&self, _dst: &mut [u16], _src: &[u16], _alpha: u8) {}
        fn blend_coverage_4bit_rgb565(&self, _dst: &mut [u16], _cov: &[u8], _fg_pixel: u16) {}

        fn blend_solid_rgb565(&self, dst: &mut [u16], fg_pixel: u16, _alpha: u8) -> bool {
            let row = BLEND_ROWS.fetch_add(1, Ordering::Relaxed);
            if row == 0 {
                dst.fill(fg_pixel);
                true
            } else {
                // Exercise the byte-pair fallback path on subsequent rows.
                false
            }
        }
    }

    static ACCEL: PartialDeclineAccel = PartialDeclineAccel;
    let target = Texture::owned(8, 4, ColorFormat::RGB565Swapped).unwrap();
    let mut sw = mirui::render::SwRasterizer::AFFINE
        .with_quality(SwQuality::CRISP)
        .renderer(target);
    sw.viewport = Viewport::new(8, 4, Fixed::ONE);
    let mut renderer = BenchHybridRenderer::new(sw, BenchPixelEngine::new(Some(&ACCEL)));

    let full = Rect::new(0, 0, 8, 4);
    let opaque = DrawCommand::Fill {
        area: full,
        transform: Transform::IDENTITY,
        quad: None,
        color: Color::rgb(20, 40, 80),
        radius: Fixed::ZERO,
        opa: 255,
    };
    renderer
        .draw_request(&DrawRequest::new(&opaque, full))
        .unwrap();

    let translucent = DrawCommand::Fill {
        area: Rect::new(1, 0, 6, 3),
        transform: Transform::IDENTITY,
        quad: None,
        color: Color::rgba(200, 100, 50, 128),
        radius: Fixed::ZERO,
        opa: 255,
    };
    renderer
        .draw_request(&DrawRequest::new(&translucent, full))
        .unwrap();
    #[cfg(not(miri))]
    assert!(BLEND_ROWS.load(Ordering::Relaxed) >= 2);
}
