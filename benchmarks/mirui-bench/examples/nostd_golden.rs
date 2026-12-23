//! Emits authoritative `no_std` golden FNV-64 framebuffer hashes for `Compact` and `Embedded`
//! tiers so real MCU captures (`no_std` + `quad-aa` 2×2 supersampling) are verified bit-for-bit
//! against a true `no_std` host reference rather than desktop `std` Fixed64-SDF coverage.

use mirui_bench::{ALL_BENCHMARKS, BenchProfile, RunConfig, run_benchmark};

fn main() {
    for profile in [BenchProfile::Compact, BenchProfile::Embedded] {
        let mut cfg = RunConfig::for_profile(profile);
        cfg.phase_frames = 1;
        for spec in ALL_BENCHMARKS {
            if !spec.visual || !spec.tier_gate.is_enabled_in_build() {
                continue;
            }
            if let Some(out) = run_benchmark(spec.id, cfg, false, None, None) {
                println!(
                    "{}\t{}\t{:016x}",
                    profile.as_str(),
                    spec.id,
                    out.report.fb_hash
                );
            }
        }
    }
}
