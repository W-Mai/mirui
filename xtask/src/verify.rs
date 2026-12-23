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
    let mut run_kani = false;
    for target in targets {
        match target {
            "all" => {
                run_verus = true;
                run_miri = true;
                run_kani = true;
            }
            "verus" => run_verus = true,
            "miri" => run_miri = true,
            "kani" => run_kani = true,
            other => {
                print_usage();
                return Err(format!("unknown verify target `{other}`").into());
            }
        }
    }

    if run_verus {
        cmd_verus(&root, &versions)?;
    }
    if run_miri {
        cmd_miri(&root, &versions)?;
    }
    if run_kani {
        cmd_kani(&root, &versions)?;
    }

    println!("  ✅ verification completed.");
    Ok(())
}

fn print_usage() {
    println!("usage: cargo xtask verify [all|verus|miri|kani]");
    println!();
    println!("Runs formal verification suites pinned in {VERSIONS_FILE}:");
    println!("  verus  Unbounded SMT proofs for mirx & mirui pure math kernels");
    println!("  miri   Dynamic UB checks for mirx and mirui unsafe ECS/layout/core tests");
    println!("  kani   Bounded model checking harnesses for mirx and mirui kernels");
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
                "coding::rle::tests",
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
                "std",
                "--",
                "ecs::sparse_set::tests",
                "ecs::payload::tests",
                "ecs::commands::tests",
                "ecs::query::system::tests",
                "ecs::world::",
                "types::physical_rect::tests",
                "types::viewport::tests",
                "ui::dirty::",
                "ui::layout::",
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
    )
}

fn cmd_kani(root: &Path, versions: &ToolVersions) -> Result {
    println!(
        "  → Kani ({}) — mirx & mirui bounded proofs",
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

    run_checked(
        Command::new("cargo-kani")
            .args(["kani", "-p", "mirx", "--lib", "-j", "--output-format=terse"])
            .current_dir(root),
        "kani (mirx)",
    )?;

    run_checked(
        Command::new("cargo-kani")
            .args([
                "kani",
                "--lib",
                "--no-default-features",
                "-j",
                "--output-format=terse",
            ])
            .current_dir(root),
        "kani (mirui)",
    )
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
