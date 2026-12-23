//! Transparent composite scoring (`mirui Score v1`) combining throughput, tail latency,
//! and chronological frame-to-frame stability.

use alloc::vec::Vec;
use core::fmt::{self, Write};

use crate::metrics::BenchReport;
use crate::profile::{BenchProfile, BenchSpec, ScorePillar, find_spec};

/// Frozen formula version recorded in every exported JSON profile.
pub const SCORE_VERSION: u32 = 1;

/// Per-benchmark score & stability breakdown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemScore {
    pub id: &'static str,
    pub pillar: ScorePillar,
    pub score: f64,
    pub stability: f64,
    pub effective_us: f64,
    pub ref_us: u32,
}

/// Aggregated pillar sub-score.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PillarScore {
    pub pillar: ScorePillar,
    pub weight: f64,
    pub score: u32,
    pub stability: u32,
    pub item_count: u32,
}

/// Tier-scoped `mirui Score v1` scorecard.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreCard {
    pub version: u32,
    pub profile: BenchProfile,
    /// Weighted geometric mean across the 4 core pillars (`1,000` = smooth 60 FPS anchor).
    pub total_score: u32,
    /// Weighted stability index (`0..=100`, where `100` = zero jitter & zero tail spikes).
    pub stability: u32,
    /// Separate score for optional `Extended` 3D / offscreen benchmarks (never pollutes `total_score`).
    pub extended_score: Option<u32>,
    pub pillars: [PillarScore; 4],
    pub items: Vec<ItemScore>,
}

/// Compute one benchmark's `mirui Score v1` item score and stability coefficient `K_stab` (`0..=1`).
pub fn score_report(report: &BenchReport) -> Option<ItemScore> {
    let spec = find_spec(report.id)?;
    score_timing(spec, &report.timing)
}

/// Pure function computing `S_i` and `K_stab` from a [`BenchSpec`] and [`TimingSummary`].
pub fn score_timing(spec: &BenchSpec, timing: &crate::metrics::TimingSummary) -> Option<ItemScore> {
    if spec.ref_us == 0 || timing.sample_count == 0 {
        return None;
    }

    let avg_ns = timing.avg_ns;
    let p50_ns = timing.p50_ns;
    let p95_ns = timing.p95_ns;
    let p99_ns = timing.p99_ns;
    let jitter_ns = timing.jitter_ns;

    let (t_eff_ns, alpha, beta) = if spec.strong_perception {
        (0.50 * p50_ns + 0.30 * p95_ns + 0.20 * p99_ns, 0.35, 0.25)
    } else {
        (0.75 * avg_ns + 0.25 * p95_ns, 0.15, 0.10)
    };

    // Guard fast desktop CPUs against division by zero or sub-ns quantization.
    let clamped_eff_ns = if t_eff_ns > 1.0 { t_eff_ns } else { 1.0 };
    let p50_floor_ns = if p50_ns > 100_000.0 {
        p50_ns
    } else {
        100_000.0
    };
    let jitter_ratio = (jitter_ns / p50_floor_ns).max(0.0);
    let spike_excess = (timing.spike_ratio - 0.25).max(0.0);

    let k_stab = (1.0 / (1.0 + alpha * jitter_ratio + beta * spike_excess)).clamp(0.0, 1.0);
    let ref_ns = f64::from(spec.ref_us) * 1_000.0;
    let score = 1_000.0 * (ref_ns / clamped_eff_ns) * k_stab;

    Some(ItemScore {
        id: spec.id,
        pillar: spec.pillar,
        score,
        stability: k_stab,
        effective_us: clamped_eff_ns / 1_000.0,
        ref_us: spec.ref_us,
    })
}

fn geometric_mean(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut log_sum = 0.0;
    for &v in values {
        let clamped = if v > 1e-6 { v } else { 1e-6 };
        log_sum += libm::log(clamped);
    }
    Some(libm::exp(log_sum / (values.len() as f64)))
}

impl ScoreCard {
    /// Compute a tier-scoped `mirui Score v1` scorecard from a completed suite of reports.
    pub fn compute(profile: BenchProfile, reports: &[BenchReport]) -> Self {
        let mut items = Vec::with_capacity(reports.len());
        for report in reports {
            if let Some(item) = score_report(report) {
                items.push(item);
            }
        }

        let mut pillars = [
            PillarScore {
                pillar: ScorePillar::CoreEcs,
                weight: 0.15,
                score: 0,
                stability: 0,
                item_count: 0,
            },
            PillarScore {
                pillar: ScorePillar::Graphics,
                weight: 0.35,
                score: 0,
                stability: 0,
                item_count: 0,
            },
            PillarScore {
                pillar: ScorePillar::TextLayout,
                weight: 0.20,
                score: 0,
                stability: 0,
                item_count: 0,
            },
            PillarScore {
                pillar: ScorePillar::RealWorldUi,
                weight: 0.30,
                score: 0,
                stability: 0,
                item_count: 0,
            },
        ];

        let mut weighted_log_sum = 0.0;
        let mut weighted_stab_sum = 0.0;
        let mut active_weight = 0.0;

        for slot in &mut pillars {
            let mut scores = Vec::new();
            let mut stab_sum = 0.0;
            for item in &items {
                if item.pillar == slot.pillar {
                    scores.push(item.score);
                    stab_sum += item.stability;
                }
            }
            if let Some(gm) = geometric_mean(&scores) {
                let mean_stab = stab_sum / (scores.len() as f64);
                slot.score = libm::round(gm).max(0.0) as u32;
                slot.stability = libm::round(mean_stab * 100.0).clamp(0.0, 100.0) as u32;
                slot.item_count = scores.len() as u32;
                let gm_clamped = if gm > 1e-6 { gm } else { 1e-6 };
                weighted_log_sum += slot.weight * libm::log(gm_clamped);
                weighted_stab_sum += slot.weight * mean_stab;
                active_weight += slot.weight;
            }
        }

        let total_score = if active_weight > 0.0 {
            libm::round(libm::exp(weighted_log_sum / active_weight)).max(0.0) as u32
        } else {
            0
        };
        let stability = if active_weight > 0.0 {
            libm::round((weighted_stab_sum / active_weight) * 100.0).clamp(0.0, 100.0) as u32
        } else {
            0
        };

        let ext_scores: Vec<f64> = items
            .iter()
            .filter(|i| i.pillar == ScorePillar::Extended)
            .map(|i| i.score)
            .collect();
        let extended_score = geometric_mean(&ext_scores).map(|gm| libm::round(gm).max(0.0) as u32);

        Self {
            version: SCORE_VERSION,
            profile,
            total_score,
            stability,
            extended_score,
            pillars,
            items,
        }
    }

    /// Serialize this scorecard as strict JSON.
    pub fn write_json(&self, out: &mut dyn Write) -> fmt::Result {
        write!(
            out,
            "{{\"scoreVersion\":{},\"tier\":\"{}\",\"total\":{},\"stability\":{},",
            self.version,
            self.profile.as_str(),
            self.total_score,
            self.stability
        )?;
        match self.extended_score {
            Some(ext) => write!(out, "\"extended\":{ext},")?,
            None => out.write_str("\"extended\":null,")?,
        }
        out.write_str("\"pillars\":{")?;
        for (i, p) in self.pillars.iter().enumerate() {
            if i > 0 {
                out.write_char(',')?;
            }
            write!(
                out,
                "\"{}\":{{\"weight\":{:.2},\"score\":{},\"stability\":{},\"items\":{}}}",
                p.pillar.as_str(),
                p.weight,
                p.score,
                p.stability,
                p.item_count
            )?;
        }
        out.write_str("}}")
    }
}

#[cfg(test)]
#[path = "../tests/unit/score.rs"]
mod tests;
