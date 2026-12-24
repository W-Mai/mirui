//! Nanosecond-precision timing statistics, 6-phase breakdown, FNV-1a 64-bit hashing,
//! and zero-dependency `no_std` JSON serialization for UART & host capture.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Write};

use crate::profile::{BenchCategory, BenchProfile, BenchSpec};

/// 60 FPS frame budget in nanoseconds (`16,667 µs`).
pub const BUDGET_60FPS_NS: f64 = 16_667_000.0;
/// 30 FPS frame budget in nanoseconds (`33,333 µs`).
pub const BUDGET_30FPS_NS: f64 = 33_333_000.0;

/// Streaming `FNV-1a 64-bit` hasher for bit-exact framebuffer verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fnv64(u64);

impl Default for Fnv64 {
    fn default() -> Self {
        Self::new()
    }
}

impl Fnv64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    #[inline]
    pub const fn new() -> Self {
        Self(Self::OFFSET_BASIS)
    }

    #[inline]
    pub fn update(&mut self, bytes: &[u8]) {
        let mut hash = self.0;
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(Self::PRIME);
        }
        self.0 = hash;
    }

    #[inline]
    pub const fn finish(self) -> u64 {
        self.0
    }

    #[inline]
    pub fn hash_bytes(bytes: &[u8]) -> u64 {
        let mut h = Self::new();
        h.update(bytes);
        h.finish()
    }
}

/// Nanosecond-precision timing & perceptual stability statistics over chronological samples.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TimingSummary {
    pub sample_count: u32,
    pub avg_ns: f64,
    pub p50_ns: f64,
    pub p95_ns: f64,
    pub p99_ns: f64,
    pub min_ns: f64,
    pub max_ns: f64,
    /// Mean absolute difference between consecutive chronological samples: `mean(|t[k] - t[k-1]|)`.
    pub jitter_ns: f64,
    /// Tail spike ratio: `(p99_us - p50_us) / max(p50_us, 100.0)`.
    pub spike_ratio: f64,
    /// Percentage of samples meeting `<= 16,667 µs` (for visual benchmarks).
    pub within_60fps_pct: f64,
    /// Percentage of samples meeting `<= 33,333 µs` (for visual benchmarks).
    pub within_30fps_pct: f64,
    /// Percentage of samples meeting `<= ref_us` (meaningful for non-rendering `Core & ECS` items).
    pub within_ref_pct: f64,
    /// Derived frame / iteration rate (`1e9 / max(avg_ns, 1.0)`).
    pub fps: f64,
}

impl TimingSummary {
    /// Compute full timing & stability metrics from **chronological** nanosecond samples.
    ///
    /// Chronological order is preserved when computing `jitter_ns`; a sorted copy is used
    /// solely for percentile extraction (`min / p50 / p95 / p99 / max`).
    pub fn from_chronological_ns(samples_ns: &[f64], ref_us: u32) -> Self {
        if samples_ns.is_empty() {
            return Self::default();
        }
        let n = samples_ns.len();
        let sum: f64 = samples_ns.iter().copied().sum();
        let avg_ns = sum / (n as f64);

        let jitter_ns = if n >= 2 {
            let diff_sum: f64 = samples_ns.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
            diff_sum / ((n - 1) as f64)
        } else {
            0.0
        };

        let ref_ns = if ref_us > 0 {
            f64::from(ref_us) * 1_000.0
        } else {
            BUDGET_60FPS_NS
        };
        let mut ok_60 = 0usize;
        let mut ok_30 = 0usize;
        let mut ok_ref = 0usize;
        for &s in samples_ns {
            if s <= BUDGET_60FPS_NS {
                ok_60 += 1;
            }
            if s <= BUDGET_30FPS_NS {
                ok_30 += 1;
            }
            if s <= ref_ns {
                ok_ref += 1;
            }
        }

        let mut sorted = Vec::with_capacity(n);
        sorted.extend_from_slice(samples_ns);
        sorted.sort_by(|a, b| a.total_cmp(b));

        let min_ns = sorted[0];
        let max_ns = sorted[n - 1];
        let p50_ns = percentile(&sorted, 50);
        let p95_ns = percentile(&sorted, 95);
        let p99_ns = percentile(&sorted, 99);

        let p50_us = p50_ns / 1_000.0;
        let p99_us = p99_ns / 1_000.0;
        let denom = if p50_us > 100.0 { p50_us } else { 100.0 };
        let spike_ratio = ((p99_us - p50_us) / denom).max(0.0);

        let eff_avg = if avg_ns > 1.0 { avg_ns } else { 1.0 };

        Self {
            sample_count: n as u32,
            avg_ns,
            p50_ns,
            p95_ns,
            p99_ns,
            min_ns,
            max_ns,
            jitter_ns,
            spike_ratio,
            within_60fps_pct: (ok_60 as f64) * 100.0 / (n as f64),
            within_30fps_pct: (ok_30 as f64) * 100.0 / (n as f64),
            within_ref_pct: (ok_ref as f64) * 100.0 / (n as f64),
            fps: 1_000_000_000.0 / eff_avg,
        }
    }

    #[inline]
    pub fn avg_us(&self) -> f64 {
        self.avg_ns / 1_000.0
    }

    #[inline]
    pub fn p50_us(&self) -> f64 {
        self.p50_ns / 1_000.0
    }

    #[inline]
    pub fn p95_us(&self) -> f64 {
        self.p95_ns / 1_000.0
    }

    #[inline]
    pub fn p99_us(&self) -> f64 {
        self.p99_ns / 1_000.0
    }

    #[inline]
    pub fn min_us(&self) -> f64 {
        self.min_ns / 1_000.0
    }

    #[inline]
    pub fn max_us(&self) -> f64 {
        self.max_ns / 1_000.0
    }

    #[inline]
    pub fn jitter_us(&self) -> f64 {
        self.jitter_ns / 1_000.0
    }
}

fn percentile(sorted: &[f64], pct: usize) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    let idx = ((n.saturating_sub(1)) * pct + 50) / 100;
    sorted[idx.min(n - 1)]
}

/// Mean 6-phase wall-time breakdown collected during Pass 2 via `BenchTimingPlugin`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhaseBreakdown {
    pub frames: u32,
    pub input_ns: f64,
    pub systems_ns: f64,
    pub layout_ns: f64,
    pub render_ns: f64,
    pub flush_ns: f64,
    pub seed_prev_ns: f64,
}

impl PhaseBreakdown {
    #[inline]
    pub fn total_ns(&self) -> f64 {
        self.input_ns
            + self.systems_ns
            + self.layout_ns
            + self.render_ns
            + self.flush_ns
            + self.seed_prev_ns
    }
}

/// Domain-specific throughput metric (`M Entities/s`, `kLines/s`, `MPix/s`, `kGlyphs/s`, etc.).
#[derive(Clone, Debug, PartialEq)]
pub struct ThroughputMetric {
    pub label: &'static str,
    pub unit: &'static str,
    pub value: f64,
}

impl ThroughputMetric {
    pub const fn new(label: &'static str, unit: &'static str, value: f64) -> Self {
        Self { label, unit, value }
    }
}

/// Dirty-region pixel statistics plus representative `[x, y, w, h]` rectangles for SVG overlays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DirtySummary {
    pub avg_dirty_px: f64,
    pub max_dirty_px: u64,
    pub dirty_ratio: f64,
    pub sample_rects: Vec<[u16; 4]>,
}

/// Snapshot of dynamic heap usage & allocation counters collected via an optional
/// board- or host-supplied [`MemoryProfiler`] (typically wrapping `#[global_allocator]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemorySnapshot {
    /// Current live bytes in fast on-chip / primary RAM heap (SRAM / DTCM / Host RAM).
    pub internal_live_bytes: u64,
    /// Peak live bytes in fast on-chip / primary RAM heap since last [`MemoryProfiler::reset_window`].
    pub internal_peak_bytes: u64,
    /// Current live bytes in external RAM heap (PSRAM / SDRAM), `0` when absent.
    pub external_live_bytes: u64,
    /// Peak live bytes in external RAM heap since last [`MemoryProfiler::reset_window`].
    pub external_peak_bytes: u64,
    /// Cumulative `alloc` + `realloc` call count since last [`MemoryProfiler::reset_window`].
    pub alloc_count: u64,
    /// Cumulative allocated bytes since last [`MemoryProfiler::reset_window`].
    pub alloc_bytes: u64,
}

/// Optional runtime allocator probe injected into [`crate::RunConfig`] so every benchmark
/// reports exact peak internal/external heap bytes and steady-state `allocs/frame` without
/// `mirui-bench` taking ownership of `#[global_allocator]`.
pub trait MemoryProfiler: Sync {
    /// Reset peak watermarks to current live bytes and zero allocation counters.
    fn reset_window(&self);
    /// Capture current live bytes, window peaks, and allocation counts.
    fn snapshot(&self) -> MemorySnapshot;
    /// Temporarily pause tracking (used while allocating host PNG export buffers).
    fn pause(&self) {}
    /// Resume tracking after [`Self::pause`].
    fn resume(&self) {}
}

/// Per-benchmark runtime heap usage and steady-state allocation profile.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MemorySummary {
    /// Peak fast on-chip / primary RAM heap delta used by this benchmark (bytes).
    pub peak_internal_bytes: u64,
    /// Peak external RAM (PSRAM / SDRAM) heap delta used by this benchmark (bytes).
    pub peak_external_bytes: u64,
    /// Total peak heap delta (`peak_internal_bytes + peak_external_bytes`).
    pub peak_total_bytes: u64,
    /// Mean heap allocations (`alloc` + `realloc`) per frame/step during Pass 1 steady state.
    pub steady_allocs_per_frame: f64,
    /// Mean allocated bytes per frame/step during Pass 1 steady state.
    pub steady_alloc_bytes_per_frame: f64,
}

/// Complete measurement output for one benchmark run.
#[derive(Clone, Debug)]
pub struct BenchReport {
    pub id: &'static str,
    pub category: BenchCategory,
    pub profile: BenchProfile,
    pub timing: TimingSummary,
    pub phases: PhaseBreakdown,
    pub dirty: DirtySummary,
    pub throughput: ThroughputMetric,
    pub submetrics: Vec<ThroughputMetric>,
    pub fb_hash: u64,
    pub memory: Option<MemorySummary>,
}

impl BenchReport {
    pub fn spec(&self) -> Option<&'static BenchSpec> {
        crate::profile::find_spec(self.id)
    }

    /// Write this report as compact, strict RFC-8259 JSON (suitable for UART lines or host export).
    pub fn write_json(&self, out: &mut dyn Write) -> fmt::Result {
        write!(
            out,
            "{{\"id\":\"{}\",\"category\":\"{}\",\"tier\":\"{}\",\"fbHash\":\"{:016x}\",",
            self.id,
            self.category.as_str(),
            self.profile.as_str(),
            self.fb_hash
        )?;
        write!(
            out,
            "\"timing\":{{\"samples\":{},\"avgUs\":{:.3},\"p50Us\":{:.3},\"p95Us\":{:.3},\"p99Us\":{:.3},\"minUs\":{:.3},\"maxUs\":{:.3},\"jitterUs\":{:.3},\"spikeRatio\":{:.4},\"within60FpsPct\":{:.2},\"within30FpsPct\":{:.2},\"withinRefPct\":{:.2},\"fps\":{:.2}}},",
            self.timing.sample_count,
            self.timing.avg_us(),
            self.timing.p50_us(),
            self.timing.p95_us(),
            self.timing.p99_us(),
            self.timing.min_us(),
            self.timing.max_us(),
            self.timing.jitter_us(),
            self.timing.spike_ratio,
            self.timing.within_60fps_pct,
            self.timing.within_30fps_pct,
            self.timing.within_ref_pct,
            self.timing.fps,
        )?;
        write!(
            out,
            "\"phasesUs\":{{\"input\":{:.3},\"systems\":{:.3},\"layout\":{:.3},\"render\":{:.3},\"flush\":{:.3},\"seedPrev\":{:.3}}},",
            self.phases.input_ns / 1_000.0,
            self.phases.systems_ns / 1_000.0,
            self.phases.layout_ns / 1_000.0,
            self.phases.render_ns / 1_000.0,
            self.phases.flush_ns / 1_000.0,
            self.phases.seed_prev_ns / 1_000.0,
        )?;
        write!(
            out,
            "\"dirty\":{{\"avgPx\":{:.1},\"maxPx\":{},\"ratio\":{:.4},\"rects\":[",
            self.dirty.avg_dirty_px, self.dirty.max_dirty_px, self.dirty.dirty_ratio
        )?;
        for (i, r) in self.dirty.sample_rects.iter().enumerate() {
            if i > 0 {
                out.write_char(',')?;
            }
            write!(out, "[{},{},{},{}]", r[0], r[1], r[2], r[3])?;
        }
        write!(
            out,
            "]}},\"throughput\":{{\"label\":\"{}\",\"unit\":\"{}\",\"value\":{:.3}}},\"submetrics\":[",
            self.throughput.label, self.throughput.unit, self.throughput.value
        )?;
        for (i, m) in self.submetrics.iter().enumerate() {
            if i > 0 {
                out.write_char(',')?;
            }
            write!(
                out,
                "{{\"label\":\"{}\",\"unit\":\"{}\",\"value\":{:.3}}}",
                m.label, m.unit, m.value
            )?;
        }
        out.write_str("]")?;
        if let Some(mem) = self.memory {
            write!(
                out,
                ",\"memory\":{{\"peakInternalBytes\":{},\"peakExternalBytes\":{},\"peakTotalBytes\":{},\"steadyAllocsPerFrame\":{:.3},\"steadyAllocBytesPerFrame\":{:.1}}}",
                mem.peak_internal_bytes,
                mem.peak_external_bytes,
                mem.peak_total_bytes,
                mem.steady_allocs_per_frame,
                mem.steady_alloc_bytes_per_frame,
            )?;
        }
        out.write_char('}')
    }

    pub fn to_json_string(&self) -> String {
        let mut s = String::with_capacity(512);
        let _ = self.write_json(&mut s);
        s
    }
}

#[cfg(test)]
#[path = "../tests/unit/metrics.rs"]
mod tests;
