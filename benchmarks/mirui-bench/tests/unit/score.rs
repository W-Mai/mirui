use super::*;
use crate::metrics::{DirtySummary, PhaseBreakdown, ThroughputMetric, TimingSummary};
use crate::profile::{ALL_BENCHMARKS, BenchCategory, BenchProfile, ScorePillar};

fn make_constant_report(id: &'static str, profile: BenchProfile, us: f64) -> BenchReport {
    let spec = find_spec(id).expect("spec exists");
    let samples = [us * 1_000.0; 16];
    BenchReport {
        id,
        category: spec.category,
        profile,
        timing: TimingSummary::from_chronological_ns(&samples, spec.ref_us),
        phases: PhaseBreakdown::default(),
        dirty: DirtySummary::default(),
        throughput: ThroughputMetric::new("fps", "FPS", 60.0),
        submetrics: alloc::vec::Vec::new(),
        fb_hash: 0,
        steady_allocs_per_frame: None,
        peak_heap_bytes: None,
    }
}

#[test]
fn exact_reference_timings_produce_score_1000_and_stability_100() {
    let mut reports = alloc::vec::Vec::new();
    for spec in ALL_BENCHMARKS {
        if spec.ref_us > 0 && spec.pillar != ScorePillar::Extended {
            reports.push(make_constant_report(
                spec.id,
                BenchProfile::Embedded,
                f64::from(spec.ref_us),
            ));
        }
    }
    let card = ScoreCard::compute(BenchProfile::Embedded, &reports);
    assert_eq!(card.version, SCORE_VERSION);
    assert_eq!(card.profile, BenchProfile::Embedded);
    assert_eq!(card.total_score, 1_000);
    assert_eq!(card.stability, 100);
    assert!(card.extended_score.is_none());
    for p in card.pillars {
        assert_eq!(p.score, 1_000);
        assert_eq!(p.stability, 100);
    }
}

#[test]
fn jitter_penalizes_composite_scenes_more_strongly_than_capability_items() {
    let cap_spec = find_spec("cap_rect_fill_blend").unwrap();
    let scene_spec = find_spec("scene_orbit_cockpit").unwrap();
    // Same mean (12 ms), oscillating 6 ms <-> 18 ms.
    let samples = [
        6_000_000.0,
        18_000_000.0,
        6_000_000.0,
        18_000_000.0,
        6_000_000.0,
        18_000_000.0,
    ];
    let cap_score = score_timing(
        cap_spec,
        &TimingSummary::from_chronological_ns(&samples, cap_spec.ref_us),
    )
    .unwrap();
    let scene_score = score_timing(
        scene_spec,
        &TimingSummary::from_chronological_ns(&samples, scene_spec.ref_us),
    )
    .unwrap();
    assert!(scene_score.stability < cap_score.stability);
}

#[test]
fn extended_benchmarks_do_not_pollute_core_score() {
    let mut reports = alloc::vec::Vec::new();
    for spec in ALL_BENCHMARKS {
        if spec.ref_us > 0 && spec.pillar != ScorePillar::Extended {
            reports.push(make_constant_report(
                spec.id,
                BenchProfile::Rich,
                f64::from(spec.ref_us),
            ));
        }
    }
    let baseline = ScoreCard::compute(BenchProfile::Rich, &reports);
    // Add an intentionally slow Extended item (10x slower than reference).
    reports.push(make_constant_report(
        "cap_transform_3d",
        BenchProfile::Rich,
        166_670.0,
    ));
    let with_ext = ScoreCard::compute(BenchProfile::Rich, &reports);
    assert_eq!(with_ext.total_score, baseline.total_score);
    assert_eq!(with_ext.extended_score, Some(100));
}

#[test]
fn sub_nanosecond_fast_desktop_samples_never_divide_by_zero() {
    let spec = find_spec("core_ecs_iter_mutate").unwrap();
    let timing = TimingSummary::from_chronological_ns(&[0.0, 0.0, 0.0], spec.ref_us);
    let item = score_timing(spec, &timing).unwrap();
    assert!(item.score.is_finite() && item.score > 0.0);
    assert_eq!(spec.category, BenchCategory::CoreEcs);
}
