use super::*;

#[test]
fn timing_summary_preserves_chronological_jitter_before_sorting() {
    // Alternating fast/slow frames: sorted order would hide the 10ms frame-to-frame oscillation.
    let samples = [
        5_000_000.0,
        15_000_000.0,
        5_000_000.0,
        15_000_000.0,
        5_000_000.0,
    ];
    let summary = TimingSummary::from_chronological_ns(&samples, 16_667);
    assert_eq!(summary.sample_count, 5);
    assert!((summary.jitter_us() - 10_000.0).abs() < 1e-6);
    assert!((summary.min_us() - 5_000.0).abs() < 1e-6);
    assert!((summary.max_us() - 15_000.0).abs() < 1e-6);
    assert!((summary.within_60fps_pct - 100.0).abs() < 1e-6);
    assert!((summary.within_ref_pct - 100.0).abs() < 1e-6);
}

#[test]
fn fnv64_matches_standard_test_vector() {
    assert_eq!(Fnv64::hash_bytes(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(Fnv64::hash_bytes(b"foobar"), 0x8594_4171_f739_67e8);
}
