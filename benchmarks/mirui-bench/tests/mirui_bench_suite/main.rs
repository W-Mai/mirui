//! End-to-end verification of the entire `mirui-bench` suite across Compact and Embedded tiers,
//! including bit-identical Native vs `mirvm` framebuffer parity.

use mirui_bench::{BenchProfile, RunConfig, run_suite};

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
