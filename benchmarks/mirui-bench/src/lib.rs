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
pub mod metrics;
pub mod profile;
pub mod runner;
pub mod score;
pub mod surface;
pub mod theme;

pub use assets::{BenchFontPlugin, BenchTextures, FONT_CJK, FONT_DISPLAY_SDF, ui_font_stack};
pub use metrics::{
    BenchReport, DirtySummary, Fnv64, PhaseBreakdown, ThroughputMetric, TimingSummary,
};
pub use profile::{
    ALL_BENCHMARKS, BenchCategory, BenchProfile, BenchSpec, BenchTierGate, ScorePillar, find_spec,
};
pub use runner::{
    BenchMode, BenchTimingPlugin, PhaseCollector, PixelKernelAccelerator, RunConfig,
    SnapshotCapture, VisualRunOutput,
};
pub use score::{ItemScore, PillarScore, SCORE_VERSION, ScoreCard};
pub use surface::{BenchSurface, FrameFlushRecord, NoopBenchFlush};
pub use theme::{BENCH_DARK_ID, install_theme, orbit_dark_theme};
