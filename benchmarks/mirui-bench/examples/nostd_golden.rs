//! Emits authoritative `no_std` golden FNV-64 framebuffer hashes for `Compact` and `Embedded`
//! tiers so real MCU captures (`no_std` + `quad-aa` 2×2 supersampling, or `--crisp` with
//! `SwQuality::CRISP` + multi-strike `A4` bitmap fonts and optional `quad-aa` disabled) are
//! verified bit-for-bit against a true `no_std` host reference.

use mirui_bench::{
    ALL_BENCHMARKS, BenchFontMode, BenchProfile, RunConfig, SwQuality, TextEngine, run_benchmark,
};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let crisp = args.iter().any(|a| a == "--crisp");
    let simple_text = args.iter().any(|a| a == "--simple-text");
    let band_height = args
        .windows(2)
        .find(|w| w[0] == "--band")
        .and_then(|w| w[1].parse::<u16>().ok());
    for profile in [BenchProfile::Compact, BenchProfile::Embedded] {
        let mut cfg = RunConfig::for_profile(profile);
        cfg.phase_frames = 1;
        if crisp {
            cfg = cfg
                .with_quality(SwQuality::CRISP)
                .with_font_mode(BenchFontMode::MultiStrikeA4);
        }
        if simple_text {
            cfg = cfg.with_text_engine(TextEngine::SIMPLE);
        }
        if let Some(lines) = band_height {
            cfg = cfg.with_band_height(Some(lines));
        }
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
