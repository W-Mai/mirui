use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Result, project_root};

const VERSIONS_FILE: &str = ".github/verify-versions.env";

struct ToolVersions {
    kani_version: String,
    verus_release: String,
    verus_version: String,
    verus_toolchain: String,
    miri_toolchain: String,
}

impl ToolVersions {
    fn load(root: &Path) -> Result<Self> {
        let path = root.join(VERSIONS_FILE);
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        let mut map = BTreeMap::new();
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                map.insert(k.trim().to_owned(), v.trim().to_owned());
            }
        }
        let get = |key: &str| -> Result<String> {
            map.get(key)
                .cloned()
                .ok_or_else(|| format!("missing `{key}` in {VERSIONS_FILE}").into())
        };
        Ok(Self {
            kani_version: get("KANI_VERSION")?,
            verus_release: get("VERUS_RELEASE")?,
            verus_version: get("VERUS_VERSION")?,
            verus_toolchain: get("VERUS_TOOLCHAIN")?,
            miri_toolchain: get("MIRI_TOOLCHAIN")?,
        })
    }
}

struct KaniShard {
    name: &'static str,
    harness_filters: &'static [&'static str],
}

const MIRUI_KANI_SHARDS: &[KaniShard] = &[
    KaniShard {
        name: "kani-mirui-sw",
        harness_filters: &["render::backends::"],
    },
    KaniShard {
        name: "kani-mirui-render",
        harness_filters: &[
            "render::band::",
            "render::partial::",
            "render::raster::",
            "render::renderer::",
            "render::sampling::",
            "render::scratch::",
            "render::texture::",
        ],
    },
    KaniShard {
        name: "kani-mirui-ui",
        harness_filters: &["ui::dirty::", "ui::layout::"],
    },
    KaniShard {
        name: "kani-mirui-core",
        harness_filters: &["core::", "ecs::", "types::", "surface::", "ui::widgets::"],
    },
];

pub(crate) fn run(args: &[String]) -> Result {
    let root = PathBuf::from(project_root());
    let versions = ToolVersions::load(&root)?;

    let targets: Vec<&str> = if args.is_empty() {
        vec!["verus", "miri", "kani"]
    } else {
        args.iter().map(String::as_str).collect()
    };

    if targets
        .iter()
        .any(|&a| matches!(a, "-h" | "--help" | "help"))
    {
        print_usage();
        return Ok(());
    }

    let mut run_verus = false;
    let mut run_miri = false;
    let mut run_kani_mirx = false;
    let mut run_kani_mirui_all = false;
    let mut kani_mirui_shards: Vec<&'static KaniShard> = Vec::new();
    for target in targets {
        match target {
            "all" => {
                run_verus = true;
                run_miri = true;
                run_kani_mirx = true;
                run_kani_mirui_all = true;
            }
            "verus" => run_verus = true,
            "miri" => run_miri = true,
            "kani" => {
                run_kani_mirx = true;
                run_kani_mirui_all = true;
            }
            "kani-mirx" => run_kani_mirx = true,
            "kani-mirui" => run_kani_mirui_all = true,
            other => {
                if let Some(shard) = MIRUI_KANI_SHARDS.iter().find(|s| s.name == other) {
                    if !kani_mirui_shards.iter().any(|s| s.name == shard.name) {
                        kani_mirui_shards.push(shard);
                    }
                } else {
                    print_usage();
                    return Err(format!("unknown verify target `{other}`").into());
                }
            }
        }
    }

    if run_verus {
        cmd_verus(&root, &versions)?;
    }
    if run_miri {
        cmd_miri(&root, &versions)?;
    }
    if run_kani_mirx || run_kani_mirui_all || !kani_mirui_shards.is_empty() {
        cmd_kani(
            &root,
            &versions,
            run_kani_mirx,
            run_kani_mirui_all,
            &kani_mirui_shards,
        )?;
    }

    println!("  ✅ verification completed.");
    Ok(())
}

fn print_usage() {
    println!(
        "usage: cargo xtask verify [all|verus|miri|kani|kani-mirx|kani-mirui|kani-mirui-sw|kani-mirui-render|kani-mirui-ui|kani-mirui-core]"
    );
    println!();
    println!("Runs formal verification suites pinned in {VERSIONS_FILE}:");
    println!("  verus              Unbounded SMT proofs for mirx & mirui pure math kernels");
    println!(
        "  miri               Dynamic UB checks for mirx and mirui ECS/layout/render/core tests"
    );
    println!("  kani               Bounded model checking harnesses for mirx and mirui kernels");
    println!("  kani-mirx          Bounded model checking harnesses for mirx only");
    println!("  kani-mirui         Bounded model checking harnesses for all mirui (+ tui) modules");
    println!("  kani-mirui-sw      mirui Kani shard: software rasterizer backends");
    println!("  kani-mirui-render  mirui Kani shard: band/partial/raster/sampling/scratch/pixels");
    println!("  kani-mirui-ui      mirui Kani shard: dirty regions & flexbox/layout solver");
    println!(
        "  kani-mirui-core    mirui Kani shard: core/ecs/types/surface(transport+tui)/widgets"
    );
}

fn cmd_verus(root: &Path, versions: &ToolVersions) -> Result {
    println!(
        "  → Verus ({}) — mirx & mirui proofs",
        versions.verus_version
    );
    let verus_bin = find_verus_binary().ok_or_else(|| {
        format!(
            "verus binary not found. Set VERUS_BIN, add `verus` to PATH, or unpack {} into ~/.local/share/verus/ (requires rustup toolchain `{}`)",
            versions.verus_release, versions.verus_toolchain
        )
    })?;

    let ver = Command::new(&verus_bin)
        .arg("--version")
        .output()
        .map_err(|e| format!("failed to run {}: {e}", verus_bin.display()))?;
    if !ver.status.success() {
        return Err(format!(
            "verus --version failed:\n{}",
            String::from_utf8_lossy(&ver.stderr)
        )
        .into());
    }
    let ver_stdout = String::from_utf8_lossy(&ver.stdout);
    if !ver_stdout.contains(&versions.verus_version) {
        eprintln!(
            "  ⚠ verus version mismatch: expected {}, got:\n{}",
            versions.verus_version,
            ver_stdout.trim()
        );
    }

    for (label, root_file) in [
        ("verus (mirx)", "mirx/proofs/verus/lib.rs"),
        ("verus (mirui)", "proofs/verus/lib.rs"),
    ] {
        run_checked(
            Command::new(&verus_bin)
                .args(["--crate-type=lib", "--edition=2024", root_file, "--time"])
                .current_dir(root),
            label,
        )?;
    }
    Ok(())
}

fn find_verus_binary() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("VERUS_BIN") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
    }
    if Command::new("verus")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return Some(PathBuf::from("verus"));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let candidates = [
        home.join(".local/share/verus/verus-arm64-macos/verus"),
        home.join(".local/share/verus/verus-x86-macos/verus"),
        home.join(".local/share/verus/verus-x86-linux/verus"),
        home.join(".local/share/verus/verus-arm64-linux/verus"),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

fn cmd_miri(root: &Path, versions: &ToolVersions) -> Result {
    println!(
        "  → Miri ({}) — mirx & mirui core UB checks",
        versions.miri_toolchain
    );
    let cargo_path = rustup_toolchain_cargo(&versions.miri_toolchain).ok_or_else(|| {
        format!(
            "nightly Miri toolchain `{}` not found (install: rustup toolchain install {} --component miri --component rust-src)",
            versions.miri_toolchain, versions.miri_toolchain
        )
    })?;
    let bin_dir = cargo_path
        .parent()
        .ok_or("failed to determine nightly cargo bin directory")?;
    let path_env = prepend_to_path(bin_dir);

    let check = Command::new(&cargo_path)
        .args(["miri", "--version"])
        .env("PATH", &path_env)
        .output()
        .map_err(|e| format!("failed to execute cargo miri: {e}"))?;
    if !check.status.success() {
        return Err(format!(
            "cargo miri unavailable on toolchain `{}` (install: rustup component add --toolchain {} miri rust-src)",
            versions.miri_toolchain, versions.miri_toolchain
        )
        .into());
    }

    run_checked(
        Command::new(&cargo_path)
            .args([
                "miri",
                "test",
                "-p",
                "mirx",
                "--lib",
                "--",
                "alignment::tests",
                "format::tests",
                "crc32::tests",
                "header::tests",
                "reader::entry::tests",
                "reader::entry::range_tests",
                "coding::id_tests",
                "coding::rle::tests",
                "coding::pixel::tests",
                "coding::frame_delta::tests",
                "coding::frequency::tests",
                "coding::lz4::tests",
                "media::coding::tests",
                "media::index::tests",
                "media::index::aligned_tests",
                "media::integrity::tests",
                "media::selection::tests",
                "media::tests",
                "image::grid::tests",
                "image::layout::tests",
                "image::plan::tests",
                "image::color::tests",
                "image::surface::tests",
                "image::memory::tests",
                "image::samples::tests",
                "font::header::tests",
                "font::identity::tests",
                "font::placement::tests",
                "font::representation::tests",
                "frames::frame_map::tests",
                "frames::keyframes::tests",
                "frames::timing::tests",
                "frames::selection::tests",
                "frames::sequence::tests",
                "scene::op::tests",
                "scene::paint::tests",
                "scene::codec::preflight::tests",
                "--skip",
                "coding::frame_delta::tests::portable_and_scalar_kernels_are_bit_exact_for_every_tail_and_pattern_period",
                "--skip",
                "coding::frequency::tests::reversible_profile_roundtrips_every_admitted_layout_and_odd_edge",
                "--skip",
                "coding::frequency::tests::quantized_color_is_bounded_while_alpha_and_indexes_remain_exact",
                "--skip",
                "coding::frequency::tests::quantized_edge_extension_preserves_constant_surfaces",
                "--skip",
                "coding::lz4::tests::literal_lengths_and_overlapping_matches_preserve_exact_bytes",
                "--skip",
                "coding::lz4::tests::encoder_workspace_is_explicit_bounded_and_reset_per_pass",
                "--skip",
                "coding::lz4::tests::encoder_extensions_windows_and_bounds_share_the_decoder_contract",
                "--skip",
                "media::tests::direct_ordinals_and_skips_read_only_the_selected_descriptor",
                "--skip",
                "media::tests::integrity_coverage_windows_match_slice_acceptance_without_reading_data",
                "--skip",
                "media::tests::whole_data_windows_match_slice_checksums_without_covering_padding",
                "--skip",
                "media::index::tests::checkpoint_boundaries_and_mixed_iterator_skips_preserve_coverage",
                "--skip",
                "media::index::aligned_tests::aligned_length_forms_keep_exact_ranges_and_bounded_bidirectional_access",
                "--skip",
                "media::selection::tests::selection_forms_share_rank_select_and_iterator_semantics",
                "--skip",
                "scene::codec::preflight::tests::every_truncated_complex_body_is_rejected_without_panicking",
            ])
            .env("PATH", &path_env)
            .current_dir(root),
        "miri (mirx)",
    )?;

    run_checked(
        Command::new(&cargo_path)
            .args([
                "miri",
                "test",
                "--lib",
                "--features",
                "std,tui",
                "--",
                "ecs::sparse_set::tests",
                "ecs::payload::tests",
                "ecs::commands::tests",
                "ecs::query::system::tests",
                "ecs::world::",
                "core::history::tests",
                "types::physical_rect::tests",
                "types::viewport::tests",
                "render::band::tests",
                "render::scratch::tests",
                "render::renderer::physical_clip_tests",
                "render::command::composite_mode_tests",
                "render::target::tests::alpha_conversion_handles_transparent_opaque_and_saturated_channels",
                "render::texture::pixels::tests::shared_565_helpers_match_scalar_blending_in_both_byte_orders",
                "render::texture::pixels::tests::fast_565_swar_matches_invariants_bounds_and_span_parity",
                "render::font::static_bitmap::tests",
                "render::backends::sw::mix::tests",
                "render::backends::sw::blur::tests",
                "render::backends::sw::quad_aa::tests",
                "render::backends::sw::blit_fast::tests::fast_and_composite_blits_clamp_out_of_bounds_and_degenerate_inputs",
                "render::backends::sw::rect_fill::corner_check::large_radius_rounded_rect_coverage_does_not_overflow_q24_8",
                "render::backends::sw::rect_fill::corner_check::overwrite_rect_clips_out_of_bounds_coordinates_safely",
                "surface::transport::tests",
                "surface::band::tests",
                "surface::framebuf::tests",
                "surface::tui::cell_grid::tests",
                "ui::dirty::",
                "ui::layout::",
                "ui::widgets::text_document::indexed::tests",
                "ui::widgets::code_editor::tests::lex_checkpoint_invalidation_and_cursor_invariants",
                "ui::widgets::code_editor::tests::line_cache_warm_reserve_and_slot_cap_stay_bounded",
                "ui::widgets::split_pane::tests",
                "ui::widgets::popover::tests",
                "--skip",
                "ui::widgets::text_document::indexed::tests::indexed_buffer_scales_to_ten_thousand_lines_and_matches_reference_string",
                "--skip",
                "render::band::tests::target_origin_band_rendering_matches_full_frame_zero_lsb",
                "--skip",
                "render::backends::sw::blur::tests::gaussian_alpha_three_pass_decays_to_zero_at_two_radii_without_hard_edge",
                "--skip",
                "render::backends::sw::blur::tests::iir_blur_rgba8888_matches_scalar_reference_bit_for_bit_without_allocating",
                "--skip",
                "render::backends::sw::quad_aa::tests::sw_renderer_respects_color_alpha_and_transformed_blit_opa",
                "--skip",
                "render::backends::sw::quad_aa::tests::sw_quad_fill_and_transformed_blit_allocate_zero_bytes",
                "--skip",
                "ui::dirty::baseline_tests::tests::fuzz_",
                "--skip",
                "ui::dirty::physical::tests::grouping_preserves_coverage_disjointness_and_original_area_budget",
                "--skip",
                "ui::dirty::regions::tests::rectangular_union_matches_exact_coverage_cost",
                "--skip",
                "ui::dirty::regions::tests::inline_overflow_preserves_every_input_pixel_with_bounded_storage",
                "--skip",
                "ui::dirty::regions::tests::crossing_regions_preserve_the_union_without_overlapping_draws",
                "--skip",
                "ui::dirty::tests::invalidate_local_rect_maps_scroll_transform_clips_and_stays_zero_alloc",
                "--skip",
                "ui::dirty::tests::commands_invalidate_local_rect_preserves_offscreen_render_coherence",
            ])
            .env("PATH", &path_env)
            .current_dir(root),
        "miri (mirui)",
    )?;

    run_checked(
        Command::new(&cargo_path)
            .args([
                "miri",
                "test",
                "-p",
                "mirui-bench",
                "--lib",
                "--features",
                "std,quad-aa",
                "--",
                "surface::tests::accelerated_rgb565_solid_fill_and_blend_stay_sound_under_miri",
            ])
            .env("PATH", &path_env)
            .current_dir(root),
        "miri (mirui-bench)",
    )
}

fn cmd_kani(
    root: &Path,
    versions: &ToolVersions,
    run_mirx: bool,
    run_mirui_all: bool,
    mirui_shards: &[&'static KaniShard],
) -> Result {
    check_mirui_kani_shards(root)?;

    let scope_desc = if run_mirx && run_mirui_all {
        "mirx & mirui".to_owned()
    } else {
        let mut parts: Vec<&str> = Vec::new();
        if run_mirx {
            parts.push("mirx");
        }
        if run_mirui_all {
            parts.push("mirui");
        } else {
            parts.extend(mirui_shards.iter().map(|s| s.name));
        }
        parts.join(", ")
    };
    println!(
        "  → Kani ({}) — {scope_desc} bounded proofs",
        versions.kani_version
    );
    let ver = Command::new("cargo-kani").arg("--version").output().map_err(|_| {
        format!(
            "cargo-kani not found (install: cargo install --locked kani-verifier --version {} && cargo kani setup)",
            versions.kani_version
        )
    })?;
    if !ver.status.success() {
        return Err("cargo-kani --version failed".into());
    }
    let ver_stdout = String::from_utf8_lossy(&ver.stdout);
    if !ver_stdout.contains(&versions.kani_version) {
        eprintln!(
            "  ⚠ kani version mismatch: expected {}, got {}",
            versions.kani_version,
            ver_stdout.trim()
        );
    }

    let jobs_args = kani_jobs_args();

    if run_mirx {
        let mut cmd = Command::new("cargo-kani");
        cmd.args(["kani", "-p", "mirx", "--lib"]);
        cmd.args(&jobs_args);
        cmd.arg("--output-format=terse").current_dir(root);
        run_checked(&mut cmd, "kani (mirx)")?;
    }

    if run_mirui_all {
        // `tui` is a zero-dependency `no_std` feature that only adds
        // `surface::tui` harnesses, so running `--features tui` once covers all
        // core `mirui` proofs plus the TUI cell-grid proofs in a single build.
        let mut cmd = Command::new("cargo-kani");
        cmd.args([
            "kani",
            "--lib",
            "--no-default-features",
            "--features",
            "tui",
        ]);
        cmd.args(&jobs_args);
        cmd.arg("--output-format=terse").current_dir(root);
        run_checked(&mut cmd, "kani (mirui)")?;
    } else {
        for shard in mirui_shards {
            let mut cmd = Command::new("cargo-kani");
            cmd.args([
                "kani",
                "--lib",
                "--no-default-features",
                "--features",
                "tui",
            ]);
            for filter in shard.harness_filters {
                cmd.args(["--harness", filter]);
            }
            cmd.args(&jobs_args);
            cmd.arg("--output-format=terse").current_dir(root);
            run_checked(&mut cmd, shard.name)?;
        }
    }

    Ok(())
}

fn kani_jobs_args() -> Vec<String> {
    if let Ok(explicit) = std::env::var("MIRUI_KANI_JOBS") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return vec!["-j".to_owned(), trimmed.to_owned()];
        }
    }
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        // Cap concurrent CBMC SAT solvers on 16 GiB CI runners to avoid OOM kills.
        vec!["-j".to_owned(), "2".to_owned()]
    } else {
        vec!["-j".to_owned()]
    }
}

fn collect_mirui_kani_modules(root: &Path) -> Result<Vec<String>> {
    let src_dir = root.join("src");
    let mut stack = vec![src_dir.clone()];
    let mut modules = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in
            fs::read_dir(&dir).map_err(|e| format!("failed to read {}: {e}", dir.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = fs::read_to_string(&path)
                    .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
                if text.contains("mod kani_proofs;") {
                    let rel = path
                        .strip_prefix(&src_dir)
                        .map_err(|e| format!("failed to strip prefix {}: {e}", path.display()))?;
                    let mut segments: Vec<String> = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    if let Some(last) = segments.last_mut() {
                        if last == "mod.rs" || last == "lib.rs" {
                            segments.pop();
                        } else if let Some(stem) = last.strip_suffix(".rs") {
                            *last = stem.to_owned();
                        }
                    }
                    let mut prefix = segments.join("::");
                    prefix.push_str("::");
                    modules.push(prefix);
                }
            }
        }
    }
    modules.sort();
    Ok(modules)
}

fn check_mirui_kani_shards(root: &Path) -> Result {
    let modules = collect_mirui_kani_modules(root)?;
    if modules.is_empty() {
        return Err("no `mod kani_proofs;` modules discovered under src/".into());
    }

    for module in &modules {
        let matched: Vec<&str> = MIRUI_KANI_SHARDS
            .iter()
            .filter(|shard| {
                shard
                    .harness_filters
                    .iter()
                    .any(|filter| module.starts_with(filter))
            })
            .map(|shard| shard.name)
            .collect();
        match matched.as_slice() {
            [] => {
                return Err(format!(
                    "mirui Kani module `{module}` is not covered by MIRUI_KANI_SHARDS in xtask/src/verify.rs"
                )
                .into());
            }
            [_] => {}
            many => {
                return Err(format!(
                    "mirui Kani module `{module}` matches multiple shards in MIRUI_KANI_SHARDS: {}",
                    many.join(", ")
                )
                .into());
            }
        }
    }

    for shard in MIRUI_KANI_SHARDS {
        for filter in shard.harness_filters {
            if !modules.iter().any(|module| module.starts_with(filter)) {
                return Err(format!(
                    "stale Kani shard filter `{filter}` in `{}` matches no `mod kani_proofs;` under src/",
                    shard.name
                )
                .into());
            }
        }
    }

    Ok(())
}

fn rustup_toolchain_cargo(toolchain: &str) -> Option<PathBuf> {
    let out = Command::new("rustup")
        .args(["which", "--toolchain", toolchain, "cargo"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let trimmed = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

fn prepend_to_path(dir: &Path) -> std::ffi::OsString {
    let mut paths = vec![dir.to_path_buf()];
    if let Some(existing) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&existing));
    }
    std::env::join_paths(paths).unwrap_or_else(|_| dir.as_os_str().to_os_string())
}

fn run_checked(cmd: &mut Command, label: &str) -> Result {
    let status = cmd
        .status()
        .map_err(|e| format!("failed to launch {label}: {e}"))?;
    if !status.success() {
        return Err(format!("{label} exited non-zero").into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/verify.rs"]
mod tests;
