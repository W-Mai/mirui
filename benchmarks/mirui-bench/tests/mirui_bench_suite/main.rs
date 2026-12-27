//! End-to-end verification of the entire `mirui-bench` suite across Compact and Embedded tiers,
//! including bit-identical Native vs `mirvm` framebuffer parity.

use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use mirui_bench::{
    BenchProfile, MemoryProfiler, MemorySnapshot, PixelKernelAccelerator, RunConfig, SwQuality,
    run_benchmark, run_suite,
};

mirui_test_support::install_tracking_allocator!();

#[test]
fn full_suite_runs_cleanly_on_compact_tier_with_valid_scorecard_and_vm_parity() {
    let config = RunConfig::for_profile(BenchProfile::Compact).with_frames(2, 6, 3);
    let out = run_suite(config, true, None, None, |_report| {});

    assert_eq!(out.profile, BenchProfile::Compact);
    assert!(
        out.reports.len() >= 20,
        "expected >= 20 benchmarks with all features enabled, got {}",
        out.reports.len()
    );
    assert!(out.scorecard.total_score > 0);
    assert!(out.scorecard.stability <= 100);
    for p in out.scorecard.pillars {
        assert!(p.item_count > 0, "pillar {:?} had 0 items", p.pillar);
        assert!(p.score > 0, "pillar {:?} scored 0", p.pillar);
    }

    // Verify visual benchmarks produced non-zero FNV-64 hashes and matching snapshot sizes.
    for (id, snap) in &out.snapshots {
        assert_eq!((snap.width, snap.height), (128, 128), "{id}");
        assert_eq!(snap.rgba8888.len(), 128 * 128 * 4, "{id}");
        assert_ne!(snap.fb_hash, 0, "{id} produced zero fbHash");
    }
}

#[test]
fn full_suite_runs_cleanly_on_embedded_tier() {
    let config = RunConfig::for_profile(BenchProfile::Embedded).with_frames(2, 4, 2);
    let out = run_suite(config, false, None, None, |_report| {});
    assert_eq!(out.profile, BenchProfile::Embedded);
    assert!(out.scorecard.total_score > 0);
    // Verify JSON output for every report is valid UTF-8 and starts/ends cleanly.
    for report in &out.reports {
        let json = report.to_json_string();
        assert!(
            json.starts_with('{') && json.ends_with('}'),
            "bad json for {}",
            report.id
        );
    }
}

struct CountingRgb565Accelerator;

static FILL_CALLS: AtomicUsize = AtomicUsize::new(0);
static BLIT_CALLS: AtomicUsize = AtomicUsize::new(0);
static BLEND_SOLID_CALLS: AtomicUsize = AtomicUsize::new(0);

impl PixelKernelAccelerator for CountingRgb565Accelerator {
    fn name(&self) -> &'static str {
        "CountingRgb565"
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
        BLEND_SOLID_CALLS.fetch_add(1, Ordering::Relaxed);
        if alpha == 0 {
            return true;
        }
        let a5 = (u32::from(alpha) + 4) >> 3;
        if a5 == 0 {
            return true;
        }
        if a5 >= 32 {
            dst.fill(fg_pixel);
            return true;
        }
        let inv = 32 - a5;
        let s = u32::from(u16::from_be(fg_pixel));
        let sp = (s | (s << 16)) & 0x07E0_F81F;
        let sp_a5_r = sp * a5 + 0x0200_8010;
        for px in dst.iter_mut() {
            let d = u32::from(u16::from_be(*px));
            let dp = (d | (d << 16)) & 0x07E0_F81F;
            let out = ((sp_a5_r + dp * inv) >> 5) & 0x07E0_F81F;
            *px = ((out | (out >> 16)) as u16).to_be();
        }
        true
    }
}

#[test]
fn memory_profiler_hook_reports_peak_heap_and_steady_allocs() {
    struct MockMemoryProfiler;
    static RESET_CALLS: AtomicU64 = AtomicU64::new(0);
    static SNAP_CALLS: AtomicU64 = AtomicU64::new(0);
    static PAUSE_CALLS: AtomicU64 = AtomicU64::new(0);

    impl MemoryProfiler for MockMemoryProfiler {
        fn reset_window(&self) {
            RESET_CALLS.fetch_add(1, Ordering::Relaxed);
        }

        fn snapshot(&self) -> MemorySnapshot {
            let n = SNAP_CALLS.fetch_add(1, Ordering::Relaxed);
            MemorySnapshot {
                internal_live_bytes: 1_024,
                internal_peak_bytes: 1_024 + 65_536,
                external_live_bytes: 0,
                external_peak_bytes: 0,
                alloc_count: n * 2,
                alloc_bytes: n * 128,
            }
        }

        fn pause(&self) {
            PAUSE_CALLS.fetch_add(1, Ordering::Relaxed);
        }
    }

    static PROFILER: MockMemoryProfiler = MockMemoryProfiler;
    let cfg = RunConfig::for_profile(BenchProfile::Compact)
        .with_frames(1, 4, 1)
        .with_memory_profiler(Some(&PROFILER));
    let out = run_benchmark("cap_rect_fill_blend", cfg, true, None, None).expect("bench");
    let mem = out.report.memory.expect("memory summary populated");
    assert_eq!(mem.peak_internal_bytes, 65_536);
    assert_eq!(mem.peak_external_bytes, 0);
    assert_eq!(mem.peak_total_bytes, 65_536);
    assert!(RESET_CALLS.load(Ordering::Relaxed) >= 1);
    assert!(PAUSE_CALLS.load(Ordering::Relaxed) >= 1);
    assert!(out.report.to_json_string().contains("\"memory\":{"));
}

#[test]
fn compose_backend_pixel_accelerator_is_bit_exact_and_active() {
    static ACCEL: CountingRgb565Accelerator = CountingRgb565Accelerator;
    FILL_CALLS.store(0, Ordering::Relaxed);
    BLIT_CALLS.store(0, Ordering::Relaxed);
    BLEND_SOLID_CALLS.store(0, Ordering::Relaxed);

    for profile in [BenchProfile::Compact, BenchProfile::Embedded] {
        let cfg = RunConfig::for_profile(profile).with_frames(2, 4, 2);
        for id in [
            "cap_rect_fill_blend",
            "cap_image_blit",
            "scene_orbit_cockpit",
            "scene_media_console",
        ] {
            let base = run_benchmark(id, cfg, false, None, None).expect("base");
            let accel = run_benchmark(id, cfg, false, None, Some(&ACCEL)).expect("accel");
            assert_eq!(
                base.report.fb_hash, accel.report.fb_hash,
                "accelerated compose_backend! diverged on `{id}` ({profile:?})"
            );
        }
        // STANDARD must NEVER route translucent fills to 5-bit SWAR blend_solid_rgb565.
        assert_eq!(
            BLEND_SOLID_CALLS.load(Ordering::Relaxed),
            0,
            "STANDARD quality must not call blend_solid_rgb565"
        );
    }

    // CRISP: accelerated translucent fills must match pure SwRenderer(CRISP) 0-LSB bit-for-bit!
    for profile in [BenchProfile::Compact, BenchProfile::Embedded] {
        let cfg = RunConfig::for_profile(profile)
            .with_frames(2, 4, 2)
            .with_quality(SwQuality::CRISP);
        for id in [
            "cap_rect_fill_blend",
            "scene_orbit_cockpit",
            "scene_media_console",
        ] {
            let base = run_benchmark(id, cfg, false, None, None).expect("crisp base");
            let accel = run_benchmark(id, cfg, false, None, Some(&ACCEL)).expect("crisp accel");
            assert_eq!(
                base.report.fb_hash, accel.report.fb_hash,
                "CRISP compose_backend! diverged on `{id}` ({profile:?})"
            );
        }
    }
    assert!(
        BLEND_SOLID_CALLS.load(Ordering::Relaxed) > 0,
        "expected CRISP compose_backend! to route translucent Fill into blend_solid_rgb565"
    );
    // Directly exercise a 1:1 integer-aligned opaque RGB565Swapped Blit through `compose_backend!`
    // and assert bit-exact framebuffer output against pure `SwRenderer`.
    {
        use mirui::prelude::*;
        use mirui::render::texture::ColorFormat;
        use mirui_bench::BenchTextures;
        use mirui_bench::surface::{BenchRendererFactory, BenchSurface};

        let tex = BenchTextures::load().radar_rgb565;
        let run_blit_hash = |accel: Option<&'static dyn PixelKernelAccelerator>| -> u64 {
            let surface = BenchSurface::for_profile(BenchProfile::Compact);
            let mut app = App::builder(surface)
                .renderer(BenchRendererFactory::affine(accel))
                .build();
            let root = app.spawn_root().bg_color(Color::rgb(12, 16, 24)).id();
            let src = tex.clone();
            app.compose(root, move |cx| {
                ui! {
                    View (width: 128, height: 128, padding: Padding::px(16)) {
                        Image (src: src.clone(), width: 64, height: 64)
                    }
                }
            });
            app.tick();
            assert_eq!(app.backend.format(), ColorFormat::RGB565Swapped);
            app.backend.hash_framebuffer()
        };

        let base_hash = run_blit_hash(None);
        let accel_hash = run_blit_hash(Some(&ACCEL));
        assert_eq!(
            base_hash, accel_hash,
            "1:1 RGB565Swapped blit hash diverged"
        );
    }

    assert!(
        FILL_CALLS.load(Ordering::Relaxed) > 0,
        "expected compose_backend! to route Fill into PixelKernelAccelerator"
    );
    assert!(
        BLIT_CALLS.load(Ordering::Relaxed) > 0,
        "expected compose_backend! to route Blit into PixelKernelAccelerator"
    );
}

#[test]
fn banded_suite_matches_full_framebuffer_golden_hashes_zero_lsb() {
    struct BandRefRgb565Accelerator;

    impl PixelKernelAccelerator for BandRefRgb565Accelerator {
        fn name(&self) -> &'static str {
            "BandRefRgb565"
        }

        fn fill_solid_rgb565(&self, dst: &mut [u16], pixel: u16) {
            dst.fill(pixel);
        }

        fn copy_blit_rgb565(&self, dst: &mut [u16], src: &[u16]) {
            dst.copy_from_slice(src);
        }

        fn blend_const_alpha_rgb565(&self, _dst: &mut [u16], _src: &[u16], _alpha: u8) {}

        fn blend_coverage_4bit_rgb565(&self, _dst: &mut [u16], _cov: &[u8], _fg_pixel: u16) {}

        fn blend_solid_rgb565(&self, dst: &mut [u16], fg_pixel: u16, alpha: u8) -> bool {
            if alpha == 0 {
                return true;
            }
            let a5 = (u32::from(alpha) + 4) >> 3;
            if a5 == 0 {
                return true;
            }
            if a5 >= 32 {
                dst.fill(fg_pixel);
                return true;
            }
            let inv = 32 - a5;
            let s = u32::from(u16::from_be(fg_pixel));
            let sp = (s | (s << 16)) & 0x07E0_F81F;
            let sp_a5_r = sp * a5 + 0x0200_8010;
            for px in dst.iter_mut() {
                let d = u32::from(u16::from_be(*px));
                let dp = (d | (d << 16)) & 0x07E0_F81F;
                let out = ((sp_a5_r + dp * inv) >> 5) & 0x07E0_F81F;
                *px = ((out | (out >> 16)) as u16).to_be();
            }
            true
        }
    }

    static ACCEL: BandRefRgb565Accelerator = BandRefRgb565Accelerator;

    for (quality, text_engine) in [
        (SwQuality::STANDARD, mirui_bench::TextEngine::FULL),
        (SwQuality::CRISP, mirui_bench::TextEngine::SIMPLE),
    ] {
        let full_cfg = RunConfig::for_profile(BenchProfile::Compact)
            .with_frames(2, 4, 2)
            .with_quality(quality)
            .with_text_engine(text_engine);
        let band_cfg = full_cfg.with_band_height(Some(16));

        let full = run_suite(full_cfg, false, None, Some(&ACCEL), |_| {});
        let band = run_suite(band_cfg, false, None, Some(&ACCEL), |_| {});
        let full_banded_compatible: Vec<_> = full
            .reports
            .iter()
            .filter(|r| {
                mirui_bench::find_spec(r.id)
                    .expect("known spec")
                    .tier_gate
                    .supports_banded()
            })
            .collect();
        assert_eq!(full_banded_compatible.len(), band.reports.len());
        for (f, b) in full_banded_compatible.iter().zip(band.reports.iter()) {
            assert_eq!(f.id, b.id);
            assert_eq!(
                f.fb_hash, b.fb_hash,
                "banded fbHash diverged from full framebuffer on `{}` ({quality:?})",
                f.id
            );
            assert_eq!(
                f.dirty.max_dirty_px, b.dirty.max_dirty_px,
                "band hash verification perturbed dirty pixel accounting on `{}`",
                f.id
            );
        }
    }
}
