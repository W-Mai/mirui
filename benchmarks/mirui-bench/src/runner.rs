//! Deterministic two-pass benchmark runner, 6-phase timing plugin, and hardware SIMD hook.

use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::Cell;

use mirui::app::plugin::{Plugin, PluginContext};
use mirui::app::{App, RendererFactory};
use mirui::core::time::clock_now_ns;
use mirui::ecs::{TimingSample, World};
use mirui::render::SwQuality;
use mirui::surface::framebuf::FlushHandler;
use mirui::text::TextEngine;

use crate::assets::BenchFontMode;
use crate::metrics::{
    BenchReport, DirtySummary, MemoryProfiler, MemorySummary, PhaseBreakdown, ThroughputMetric,
    TimingSummary,
};
use crate::profile::{BenchProfile, BenchSpec};
use crate::surface::{BenchSurface, MAX_RECORDED_DIRTY_RECTS};

/// Execution mode for running the benchmark suite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchMode {
    /// Strict two-pass deterministic measurement (warmup -> Pass 1 zero-probe -> Pass 2 phases).
    Measure,
    /// Continuous visual presentation mode (desktop window or live MCU display + Scorecard).
    ShowcaseReel,
}

/// Configuration controlling frame counts and optional hardware pixel acceleration.
#[derive(Clone, Copy)]
pub struct RunConfig {
    pub profile: BenchProfile,
    pub mode: BenchMode,
    pub warmup_frames: u32,
    pub measure_frames: u32,
    pub phase_frames: u32,
    /// Optional simulation step delta in milliseconds (default: `16 ms` = 60 Hz).
    pub step_ms: u32,
    /// Optional board-level pixel accelerator routed via `compose_backend!` into `SwRenderer`.
    pub accelerator: Option<&'static dyn PixelKernelAccelerator>,
    /// Optional runtime allocator probe reporting peak SRAM/PSRAM heap and steady `allocs/frame`.
    pub memory_profiler: Option<&'static dyn MemoryProfiler>,
    /// Per-primitive software rasterization quality configuration (default: `SwQuality::STANDARD`).
    pub quality: SwQuality,
    /// UI font strike mode (default: `BenchFontMode::ScaledA4` for golden reference parity).
    pub font_mode: BenchFontMode,
    /// Paragraph layout engine (default: `TextEngine::FULL`; set `TextEngine::SIMPLE` for lightweight MCU tuning).
    pub text_engine: TextEngine,
    /// Optional strip height in physical rows for bounded-SRAM `BandSurface` rendering (`None` = full framebuffer).
    pub band_height: Option<u16>,
}

impl core::fmt::Debug for RunConfig {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RunConfig")
            .field("profile", &self.profile)
            .field("mode", &self.mode)
            .field("warmup_frames", &self.warmup_frames)
            .field("measure_frames", &self.measure_frames)
            .field("phase_frames", &self.phase_frames)
            .field("step_ms", &self.step_ms)
            .field("accelerator", &self.accelerator.map(|a| a.name()))
            .field("memory_profiler", &self.memory_profiler.is_some())
            .field("quality", &self.quality)
            .field("font_mode", &self.font_mode)
            .field("text_engine", &self.text_engine)
            .field("band_height", &self.band_height)
            .finish()
    }
}

impl RunConfig {
    pub const fn for_profile(profile: BenchProfile) -> Self {
        Self {
            profile,
            mode: BenchMode::Measure,
            warmup_frames: profile.default_warmup_frames(),
            measure_frames: profile.default_measure_frames(),
            phase_frames: profile.default_phase_frames(),
            step_ms: 16,
            accelerator: None,
            memory_profiler: None,
            quality: SwQuality::STANDARD,
            font_mode: BenchFontMode::ScaledA4,
            text_engine: TextEngine::FULL,
            band_height: None,
        }
    }

    pub const fn with_mode(mut self, mode: BenchMode) -> Self {
        self.mode = mode;
        self
    }

    pub const fn with_frames(mut self, warmup: u32, measure: u32, phase: u32) -> Self {
        self.warmup_frames = warmup;
        self.measure_frames = measure;
        self.phase_frames = phase;
        self
    }

    pub const fn with_accelerator(
        mut self,
        accelerator: Option<&'static dyn PixelKernelAccelerator>,
    ) -> Self {
        self.accelerator = accelerator;
        self
    }

    pub const fn with_memory_profiler(
        mut self,
        memory_profiler: Option<&'static dyn MemoryProfiler>,
    ) -> Self {
        self.memory_profiler = memory_profiler;
        self
    }

    pub const fn with_quality(mut self, quality: SwQuality) -> Self {
        self.quality = quality;
        self
    }

    pub const fn with_font_mode(mut self, font_mode: BenchFontMode) -> Self {
        self.font_mode = font_mode;
        self
    }

    pub const fn with_text_engine(mut self, text_engine: TextEngine) -> Self {
        self.text_engine = text_engine;
        self
    }

    pub const fn with_band_height(mut self, band_height: Option<u16>) -> Self {
        self.band_height = band_height;
        self
    }
}

/// Optional board-level pixel accelerator hook for `diag_memory_wall` (e.g. ESP32-S3 PIE SIMD).
///
/// Kept strictly inside `mirui-bench` rather than core `mirui` so chip intrinsics stay
/// isolated in board firmware crates.
pub trait PixelKernelAccelerator {
    /// Human-readable accelerator label (e.g. `"ESP32-S3 PIE 128-bit SIMD"`).
    fn name(&self) -> &'static str;

    /// Fill `dst` (`RGB565Swapped` u16 pixels) with solid `pixel`.
    fn fill_solid_rgb565(&self, dst: &mut [u16], pixel: u16);

    /// Copy `src` into `dst` (`RGB565Swapped` u16 pixels of equal length).
    fn copy_blit_rgb565(&self, dst: &mut [u16], src: &[u16]);

    /// Blend constant-alpha `src` over `dst` (`RGB565Swapped`, `alpha` in `0..=255`).
    fn blend_const_alpha_rgb565(&self, dst: &mut [u16], src: &[u16], alpha: u8);

    /// Blend 4-bit coverage nibbles (`cov` has 2 pixels per byte, high nibble first) over `dst`.
    fn blend_coverage_4bit_rgb565(&self, dst: &mut [u16], cov: &[u8], fg_pixel: u16);

    /// Blend constant solid `fg_pixel` (`RGB565Swapped` memory byte order) at `alpha` (`1..=254`)
    /// over `dst`.
    ///
    /// Returns `true` when handled; output MUST match `SwRenderer(SwQuality::CRISP)` 5-bit SWAR
    /// bit-for-bit (`0 LSB`). Returning `false` MUST leave `dst` completely unmodified.
    fn blend_solid_rgb565(&self, _dst: &mut [u16], _fg_pixel: u16, _alpha: u8) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct PhaseAccum {
    frames: u32,
    input_ns: u64,
    systems_ns: u64,
    layout_ns: u64,
    render_ns: u64,
    flush_ns: u64,
    seed_prev_ns: u64,
}

impl PhaseAccum {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn record(&mut self, sample: &TimingSample<'_>) {
        let p = sample.phases;
        if !p.clock_valid() {
            return;
        }
        self.frames = self.frames.saturating_add(1);
        self.input_ns = self.input_ns.saturating_add(p.input_ns().unwrap_or(0));
        self.systems_ns = self.systems_ns.saturating_add(p.systems_ns().unwrap_or(0));
        self.layout_ns = self.layout_ns.saturating_add(p.layout_ns().unwrap_or(0));
        self.render_ns = self.render_ns.saturating_add(p.render_ns().unwrap_or(0));
        self.flush_ns = self.flush_ns.saturating_add(p.flush_ns().unwrap_or(0));
        self.seed_prev_ns = self
            .seed_prev_ns
            .saturating_add(p.seed_prev_ns().unwrap_or(0));
    }

    fn average(self) -> PhaseBreakdown {
        if self.frames == 0 {
            return PhaseBreakdown::default();
        }
        let n = f64::from(self.frames);
        PhaseBreakdown {
            frames: self.frames,
            input_ns: (self.input_ns as f64) / n,
            systems_ns: (self.systems_ns as f64) / n,
            layout_ns: (self.layout_ns as f64) / n,
            render_ns: (self.render_ns as f64) / n,
            flush_ns: (self.flush_ns as f64) / n,
            seed_prev_ns: (self.seed_prev_ns as f64) / n,
        }
    }
}

/// Shared handle read by [`BenchRunner`] after Pass 2 without touching `App::world`.
#[derive(Clone, Default)]
pub struct PhaseCollector {
    inner: Rc<Cell<PhaseAccum>>,
}

impl PhaseCollector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&self) {
        let mut acc = self.inner.get();
        acc.reset();
        self.inner.set(acc);
    }

    pub fn breakdown(&self) -> PhaseBreakdown {
        self.inner.get().average()
    }
}

/// Zero-allocation plugin that records 6-phase `FrameTimings` only when `app.request_timings(true)`
/// is active during Pass 2 (imposing zero overhead in Pass 1).
///
/// **Inserts**
/// - resource: none
/// - system:   none
/// - view:     none
/// - entity:   none
/// - hooks:    `on_timing` (accumulates `FrameTimings` into caller-owned [`PhaseCollector`])
pub struct BenchTimingPlugin {
    collector: PhaseCollector,
}

impl BenchTimingPlugin {
    pub fn new(collector: PhaseCollector) -> Self {
        Self { collector }
    }
}

impl Plugin for BenchTimingPlugin {
    fn build(&mut self, _app: &mut PluginContext<'_>) {}

    fn on_timing(&mut self, _world: &mut World, sample: &TimingSample<'_>) {
        let mut acc = self.collector.inner.get();
        acc.record(sample);
        self.collector.inner.set(acc);
    }
}

/// Optional steady-state allocation counter callback supplied by host/test runners.
pub type AllocProbe = fn(&mut dyn FnMut()) -> usize;

/// Captures a snapshot RGBA8888 frame + dirty rects at the benchmark's designated `snapshot_frame`.
#[derive(Clone, Debug)]
pub struct SnapshotCapture {
    pub width: u16,
    pub height: u16,
    pub rgba8888: Vec<u8>,
    pub fb_hash: u64,
    pub dirty_rects: Vec<[u16; 4]>,
}

/// Result of running a visual benchmark: full measurement report plus optional golden snapshot.
pub struct VisualRunOutput {
    pub report: BenchReport,
    pub snapshot: Option<SnapshotCapture>,
}

/// Drive a fully constructed [`App`] through deterministic warmup -> Pass 1 (zero probes) ->
/// Pass 2 (6-phase timings), returning bit-verified metrics and optional PNG snapshot pixels.
///
/// `on_frame` is invoked once per frame BEFORE stepping the app (`frame_index` starts at `0`
/// for warmup frame 0 and increments monotonically across warmup and Pass 1; Pass 2 continues
/// deterministically). Pass `|_, _| {}` if the scene is driven purely by `SimTimeline`/systems.
#[allow(clippy::too_many_arguments)]
pub fn run_visual_passes<F, S, RF>(
    app: &mut App<BenchSurface<F, S>, RF>,
    spec: &'static BenchSpec,
    config: RunConfig,
    collector: &PhaseCollector,
    capture_snapshot: bool,
    mut on_frame: impl FnMut(&mut App<BenchSurface<F, S>, RF>, u32),
    compute_throughput: impl FnOnce(
        &TimingSummary,
        &DirtySummary,
    ) -> (ThroughputMetric, Vec<ThroughputMetric>),
) -> VisualRunOutput
where
    F: FlushHandler,
    S: AsRef<[u8]> + AsMut<[u8]>,
    RF: RendererFactory<BenchSurface<F, S>>,
{
    let step_ns = u64::from(config.step_ms).saturating_mul(1_000_000);
    let mut frame_cursor = 0u32;

    // 1. Warmup pass (zero timing probes)
    app.request_timings(false);
    for _ in 0..config.warmup_frames {
        on_frame(app, frame_cursor);
        app.advance_clock_ns(step_ns);
        app.try_step().unwrap_or_else(|e| {
            panic!(
                "benchmark `{}` warmup frame {} failed: {e:?}",
                spec.id, frame_cursor
            )
        });
        frame_cursor = frame_cursor.saturating_add(1);
    }

    // 2. Pass 1: Zero-probe frame latency, chronological jitter, dirty pixels, and golden snapshot
    app.backend.reset_stats();
    let measure_n = config.measure_frames.max(1) as usize;
    let mut samples_ns = Vec::with_capacity(measure_n);
    let mut max_dirty_px = 0u64;
    let mut sample_rects: Vec<[u16; 4]> = Vec::with_capacity(MAX_RECORDED_DIRTY_RECTS);
    let mut snapshot: Option<SnapshotCapture> = None;
    let mut fb_hash: u64 = 0;

    let target_snap = spec
        .snapshot_frame
        .min(config.measure_frames.saturating_sub(1));

    let steady_start = config.memory_profiler.map(|p| p.snapshot());

    for i in 0..config.measure_frames {
        on_frame(app, frame_cursor);
        app.advance_clock_ns(step_ns);
        let t0 = clock_now_ns();
        app.try_step().unwrap_or_else(|e| {
            panic!(
                "benchmark `{}` measure frame {} failed: {e:?}",
                spec.id, frame_cursor
            )
        });
        let t1 = clock_now_ns();
        samples_ns.push(t1.saturating_sub(t0) as f64);

        let last = *app.backend.last_frame();
        if last.dirty_pixels > max_dirty_px {
            max_dirty_px = last.dirty_pixels;
        }
        if i == target_snap {
            sample_rects.clear();
            for r in last.as_slice() {
                sample_rects.push([r.x(), r.y(), r.width(), r.height()]);
            }
            if app.backend.is_banded() {
                if let Some(p) = config.memory_profiler {
                    p.pause();
                }
                app.backend.set_band_hash_capture(true);
                app.render().unwrap_or_else(|e| {
                    panic!(
                        "benchmark `{}` band golden hash render failed: {e:?}",
                        spec.id
                    )
                });
                fb_hash = app.backend.hash_framebuffer();
                app.backend.set_band_hash_capture(false);
                if let Some(p) = config.memory_profiler {
                    p.resume();
                }
            } else {
                fb_hash = app.backend.hash_framebuffer();
            }
            if capture_snapshot {
                if let Some(p) = config.memory_profiler {
                    p.pause();
                }
                snapshot = Some(SnapshotCapture {
                    width: config.profile.width(),
                    height: config.profile.height(),
                    rgba8888: app.backend.copy_rgba8888(),
                    fb_hash,
                    dirty_rects: sample_rects.clone(),
                });
                if let Some(p) = config.memory_profiler {
                    p.resume();
                }
            }
        }
        frame_cursor = frame_cursor.saturating_add(1);
    }

    let memory = match (config.memory_profiler, steady_start) {
        (Some(p), Some(start)) => {
            let end = p.snapshot();
            let frames = measure_n as f64;
            Some(MemorySummary {
                peak_internal_bytes: end.internal_peak_bytes,
                peak_external_bytes: end.external_peak_bytes,
                peak_total_bytes: end
                    .internal_peak_bytes
                    .saturating_add(end.external_peak_bytes),
                steady_allocs_per_frame: (end.alloc_count.saturating_sub(start.alloc_count) as f64)
                    / frames,
                steady_alloc_bytes_per_frame: (end.alloc_bytes.saturating_sub(start.alloc_bytes)
                    as f64)
                    / frames,
            })
        }
        _ => None,
    };

    let avg_dirty_px = (app.backend.total_dirty_pixels() as f64) / (measure_n as f64);
    let dirty_ratio = avg_dirty_px / f64::from(config.profile.pixel_count().max(1));
    let dirty = DirtySummary {
        avg_dirty_px,
        max_dirty_px,
        dirty_ratio,
        sample_rects,
    };
    let timing = TimingSummary::from_chronological_ns(&samples_ns, spec.ref_us);

    // 3. Pass 2: 6-phase FrameTimings breakdown via BenchTimingPlugin
    collector.reset();
    app.request_timings(true);
    for _ in 0..config.phase_frames {
        on_frame(app, frame_cursor);
        app.advance_clock_ns(step_ns);
        let _ = app.try_step();
        frame_cursor = frame_cursor.saturating_add(1);
    }
    app.request_timings(false);
    let phases = collector.breakdown();

    let (throughput, submetrics) = compute_throughput(&timing, &dirty);

    let report = BenchReport {
        id: spec.id,
        category: spec.category,
        profile: config.profile,
        timing,
        phases,
        dirty,
        throughput,
        submetrics,
        fb_hash,
        memory,
    };

    VisualRunOutput { report, snapshot }
}

/// Measure a pure CPU / non-rendering microbenchmark in chronological batches so fast desktop
/// CPUs avoid timer quantization while keeping total wall time tiny on MCUs.
#[allow(clippy::too_many_arguments)]
pub fn run_micro_batches(
    spec: &'static BenchSpec,
    profile: BenchProfile,
    memory_profiler: Option<&'static dyn MemoryProfiler>,
    warmup_batches: u32,
    measure_batches: u32,
    inner_iters: u32,
    mut body: impl FnMut(u32),
    compute_throughput: impl FnOnce(&TimingSummary) -> (ThroughputMetric, Vec<ThroughputMetric>),
) -> BenchReport {
    let inner = inner_iters.max(1);
    let mut cursor = 0u32;
    for _ in 0..warmup_batches {
        for _ in 0..inner {
            body(cursor);
            cursor = cursor.wrapping_add(1);
        }
    }

    let n = measure_batches.max(1) as usize;
    let mut samples_ns = Vec::with_capacity(n);
    let steady_start = memory_profiler.map(|p| p.snapshot());
    for _ in 0..measure_batches {
        let t0 = clock_now_ns();
        for _ in 0..inner {
            body(cursor);
            cursor = cursor.wrapping_add(1);
        }
        let t1 = clock_now_ns();
        let per_iter_ns = (t1.saturating_sub(t0) as f64) / f64::from(inner);
        samples_ns.push(per_iter_ns);
    }

    let memory = match (memory_profiler, steady_start) {
        (Some(p), Some(start)) => {
            let end = p.snapshot();
            let iters = (n as f64) * f64::from(inner);
            Some(MemorySummary {
                peak_internal_bytes: end.internal_peak_bytes,
                peak_external_bytes: end.external_peak_bytes,
                peak_total_bytes: end
                    .internal_peak_bytes
                    .saturating_add(end.external_peak_bytes),
                steady_allocs_per_frame: (end.alloc_count.saturating_sub(start.alloc_count) as f64)
                    / iters,
                steady_alloc_bytes_per_frame: (end.alloc_bytes.saturating_sub(start.alloc_bytes)
                    as f64)
                    / iters,
            })
        }
        _ => None,
    };

    let timing = TimingSummary::from_chronological_ns(&samples_ns, spec.ref_us);
    let (throughput, submetrics) = compute_throughput(&timing);

    BenchReport {
        id: spec.id,
        category: spec.category,
        profile,
        timing,
        phases: PhaseBreakdown::default(),
        dirty: DirtySummary::default(),
        throughput,
        submetrics,
        fb_hash: 0,
        memory,
    }
}
