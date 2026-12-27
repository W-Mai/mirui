//! Standard cross-platform benchmark suite for `mirui` (`#![no_std] + alloc`).
//!
//! Organizes benchmarks into three layers:
//! - Layer 1: Core runtime / ECS (4) + graphics, typography, layout & scroll capabilities (12+2) + memory wall diagnostics (1)
//! - Layer 2: Curated composite application scenarios (3+1) in Orbit-Console visual craft
//! - Layer 3: Same-source Native vs `mirvm` dynamic module parity (`feature = "mirvm"`)

#![no_std]

extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

pub mod assets;
pub mod cap_graphics;
pub mod cap_text_layout;
pub mod core_ecs;
pub mod diag_memory;
pub mod metrics;
pub mod profile;
pub mod runner;
pub mod scenes;
pub mod score;
pub mod surface;
pub mod theme;
#[cfg(feature = "mirvm")]
pub mod vm_parity;

use alloc::vec::Vec;

pub use assets::{
    BenchFontMode, BenchFontPlugin, BenchTextures, FONT_CJK, FONT_DISPLAY_SDF, ui_font_stack,
};
pub use metrics::{
    BenchReport, DirtySummary, Fnv64, MemoryProfiler, MemorySnapshot, MemorySummary,
    PhaseBreakdown, ThroughputMetric, TimingSummary,
};
pub use mirui::render::SwQuality;
pub use mirui::text::TextEngine;
pub use profile::{
    ALL_BENCHMARKS, BenchCategory, BenchProfile, BenchSpec, BenchTierGate, ScorePillar, find_spec,
};
pub use runner::{
    BenchMode, BenchTimingPlugin, PhaseCollector, PixelKernelAccelerator, RunConfig,
    SnapshotCapture, VisualRunOutput,
};
pub use score::{ItemScore, PillarScore, SCORE_VERSION, ScoreCard};
pub use surface::{BenchRendererFactory, BenchSurface, FrameFlushRecord, NoopBenchFlush};
pub use theme::{BENCH_DARK_ID, install_theme, orbit_dark_theme};

/// Output of executing a single benchmark by ID (report + optional golden RGBA8888 snapshot).
pub struct SingleBenchOutput {
    pub report: BenchReport,
    pub snapshot: Option<SnapshotCapture>,
}

/// Output of executing the full suite for one tier profile.
pub struct SuiteRunOutput {
    pub profile: BenchProfile,
    pub reports: Vec<BenchReport>,
    pub snapshots: Vec<(&'static str, SnapshotCapture)>,
    pub scorecard: ScoreCard,
}

/// Execute a single benchmark by canonical ID, returning `None` if gated off by compile features.
pub fn run_benchmark(
    id: &str,
    mut config: RunConfig,
    capture_snapshot: bool,
    external_mem_wall: Option<(&mut [u16], &[u16])>,
    accelerator: Option<&'static dyn PixelKernelAccelerator>,
) -> Option<SingleBenchOutput> {
    if accelerator.is_some() {
        config.accelerator = accelerator;
    }
    let mem_base = config.memory_profiler.map(|p| {
        p.reset_window();
        p.snapshot()
    });
    let wrap_non_visual = |report: BenchReport| {
        Some(SingleBenchOutput {
            report,
            snapshot: None,
        })
    };
    let wrap_visual = |out: VisualRunOutput| {
        Some(SingleBenchOutput {
            report: out.report,
            snapshot: out.snapshot,
        })
    };

    let mut out = match id {
        "core_ecs_iter_mutate" => wrap_non_visual(core_ecs::run_ecs_iter_mutate(
            config.profile,
            config.memory_profiler,
        )),
        "core_ecs_spawn_despawn" => wrap_non_visual(core_ecs::run_ecs_spawn_despawn(
            config.profile,
            config.memory_profiler,
        )),
        "core_reactive_graph" => wrap_non_visual(core_ecs::run_reactive_graph(
            config.profile,
            config.memory_profiler,
        )),
        "core_event_and_anim" => wrap_non_visual(core_ecs::run_event_and_anim(
            config.profile,
            config.memory_profiler,
        )),
        "cap_rect_fill_blend" => {
            wrap_visual(cap_graphics::run_rect_fill_blend(config, capture_snapshot))
        }
        "cap_lines_polylines" => {
            wrap_visual(cap_graphics::run_lines_polylines(config, capture_snapshot))
        }
        "cap_arcs_circles" => wrap_visual(cap_graphics::run_arcs_circles(config, capture_snapshot)),
        "cap_vector_paths" => wrap_visual(cap_graphics::run_vector_paths(config, capture_snapshot)),
        "cap_image_blit" => wrap_visual(cap_graphics::run_image_blit(config, capture_snapshot)),
        "cap_image_rotate_scale" => wrap_visual(cap_graphics::run_image_rotate_scale(
            config,
            capture_snapshot,
        )),
        #[cfg(feature = "tier-projective")]
        "cap_transform_3d" => wrap_visual(cap_graphics::run_transform_3d(config, capture_snapshot)),
        "cap_text_layout" => {
            wrap_visual(cap_text_layout::run_text_layout(config, capture_snapshot))
        }
        "cap_glyph_render" => {
            wrap_visual(cap_text_layout::run_glyph_render(config, capture_snapshot))
        }
        "cap_flex_relayout" => {
            wrap_visual(cap_text_layout::run_flex_relayout(config, capture_snapshot))
        }
        "cap_dirty_and_hit_floor" => wrap_visual(cap_text_layout::run_dirty_and_hit_floor(
            config,
            capture_snapshot,
        )),
        "cap_scroll_lazylist" => wrap_visual(cap_text_layout::run_scroll_lazylist(
            config,
            capture_snapshot,
        )),
        #[cfg(feature = "tier-effects")]
        "cap_offscreen_effects" => wrap_visual(cap_text_layout::run_offscreen_effects(
            config,
            capture_snapshot,
        )),
        "diag_memory_wall" => wrap_non_visual(diag_memory::run_memory_wall(
            config.profile,
            external_mem_wall,
            accelerator,
        )),
        "scene_orbit_cockpit" => wrap_visual(scenes::run_orbit_cockpit(config, capture_snapshot)),
        "scene_chrono_dial" => wrap_visual(scenes::run_chrono_dial(config, capture_snapshot)),
        "scene_media_console" => wrap_visual(scenes::run_media_console(config, capture_snapshot)),
        #[cfg(all(feature = "tier-effects", feature = "tier-projective"))]
        "scene_glass_3d_stage" => wrap_visual(scenes::run_glass_3d_stage(config, capture_snapshot)),
        #[cfg(feature = "mirvm")]
        "vm_parity_vector_paths" => wrap_visual(vm_parity::run_vm_parity_vector_paths(
            config,
            capture_snapshot,
        )),
        #[cfg(feature = "mirvm")]
        "vm_parity_orbit_cockpit" => wrap_visual(vm_parity::run_vm_parity_orbit_cockpit(
            config,
            capture_snapshot,
        )),
        _ => None,
    };

    if let (Some(out_ref), Some(prof), Some(base)) =
        (out.as_mut(), config.memory_profiler, mem_base)
    {
        let end = prof.snapshot();
        let peak_internal = end
            .internal_peak_bytes
            .saturating_sub(base.internal_live_bytes);
        let peak_external = end
            .external_peak_bytes
            .saturating_sub(base.external_live_bytes);
        let prev = out_ref.report.memory.unwrap_or_default();
        out_ref.report.memory = Some(MemorySummary {
            peak_internal_bytes: peak_internal,
            peak_external_bytes: peak_external,
            peak_total_bytes: peak_internal.saturating_add(peak_external),
            steady_allocs_per_frame: prev.steady_allocs_per_frame,
            steady_alloc_bytes_per_frame: prev.steady_alloc_bytes_per_frame,
        });
    }

    out
}

/// Execute all enabled benchmarks strictly sequentially (construct -> warmup -> Pass 1 ->
/// Pass 2 -> hash -> drop) so peak MCU heap stays bounded.
pub fn run_suite(
    config: RunConfig,
    capture_snapshots: bool,
    mut external_mem_wall: Option<(&mut [u16], &[u16])>,
    accelerator: Option<&'static dyn PixelKernelAccelerator>,
    mut on_report: impl FnMut(&BenchReport),
) -> SuiteRunOutput {
    let mut reports = Vec::with_capacity(ALL_BENCHMARKS.len());
    let mut snapshots = Vec::new();

    for spec in ALL_BENCHMARKS {
        if !spec.tier_gate.is_enabled_in_build() {
            continue;
        }
        if config.band_height.is_some() && !spec.tier_gate.supports_banded() {
            continue;
        }
        let ext = if spec.id == "diag_memory_wall" {
            external_mem_wall.take()
        } else {
            None
        };
        if let Some(out) = run_benchmark(spec.id, config, capture_snapshots, ext, accelerator) {
            on_report(&out.report);
            if let Some(snap) = out.snapshot {
                snapshots.push((spec.id, snap));
            }
            reports.push(out.report);
        }
    }

    let scorecard = ScoreCard::compute(config.profile, &reports);
    SuiteRunOutput {
        profile: config.profile,
        reports,
        snapshots,
        scorecard,
    }
}
