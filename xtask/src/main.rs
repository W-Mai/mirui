use std::process::Command;

mod bench;
mod bench_assets;
mod ci;
mod dyn_corpus;
mod gen_mirx;
mod mirx;
mod schema;
mod test_layout;
mod verify;

mirui_test_support::install_tracking_allocator!();

/// Host [`mirui_bench::MemoryProfiler`] backed by `mirui-test-support`'s single shared
/// `TrackingAllocator` (zero duplicate `impl GlobalAlloc`).
pub struct HostMemoryProfiler;

pub static HOST_ALLOC: HostMemoryProfiler = HostMemoryProfiler;

impl HostMemoryProfiler {
    pub fn set_enabled(&self, enabled: bool) {
        mirui_test_support::alloc_track::set_tracking_enabled(enabled);
        if enabled {
            mirui_test_support::alloc_track::reset_tracking_window();
        }
    }
}

impl mirui_bench::MemoryProfiler for HostMemoryProfiler {
    fn reset_window(&self) {
        mirui_test_support::alloc_track::reset_tracking_window();
    }

    fn snapshot(&self) -> mirui_bench::MemorySnapshot {
        let s = mirui_test_support::alloc_track::current_tracking_stats();
        let live = s.allocated.saturating_sub(s.freed) as u64;
        mirui_bench::MemorySnapshot {
            internal_live_bytes: live,
            internal_peak_bytes: s.peak_live_bytes as u64,
            external_live_bytes: 0,
            external_peak_bytes: 0,
            alloc_count: s.count as u64,
            alloc_bytes: s.allocated as u64,
        }
    }

    fn pause(&self) {
        mirui_test_support::alloc_track::set_tracking_enabled(false);
    }

    fn resume(&self) {
        mirui_test_support::alloc_track::set_tracking_enabled(true);
    }
}

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const AUXILIARY_VERSIONED_MANIFESTS: &[&str] = &[".cha/plugin-src/Cargo.toml"];

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("");

    match cmd {
        "ci" => ci::run(&args[1..]),
        "schema" => schema::run(&args[1..]),
        "cha" => cmd_cha(),
        "build" => cmd_build(),
        "test" => cmd_test(),
        "lint" => cmd_lint(),
        "size" => cmd_size(),
        "wasm-check" => cmd_wasm_check(),
        "wasm-build" => cmd_wasm_build(),
        "web-serve" => cmd_web_serve(),
        "bump" => cmd_bump(args.get(1).map(|s| s.as_str()).unwrap_or("")),
        "publish" => cmd_publish(args.iter().any(|a| a == "--dry-run")),
        "release" => cmd_release(),
        "templates-bump" => cmd_templates_bump(),
        "size-gate" => cmd_size_gate(args.get(1).map(|s| s.as_str())),
        "gen-mirx" => gen_mirx::cmd_gen_mirx(&args[1..]),
        "mirx" => mirx::run(&args[1..]),
        "dyn-corpus" => dyn_corpus::run(&args[1..]),
        "verify" => verify::run(&args[1..]),
        "bench" => bench::run(&args[1..]),
        _ => {
            eprintln!(
                "usage: cargo xtask <ci [<check>...|--list]|schema <sync|check>|verify [all|verus|miri|kani]|cha|build|test|lint|size|wasm-check|wasm-build|web-serve|bump <major|minor|patch>|publish [--dry-run]|release|templates-bump|size-gate <binary>|gen-mirx <subcmd> ...|mirx <subcmd> ...|dyn-corpus [--templates <dir>] [--examples <dir>] [--potato <dir>] [--failures] [--errors]>"
            );
            std::process::exit(1);
        }
    }
}

fn cmd_wasm_check() -> Result {
    // `wasm32-unknown-unknown` is an optional rustup target; skip
    // silently when missing so host-only CI agents stay green.
    let installed = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("wasm32-unknown-unknown"))
        .unwrap_or(false);
    if !installed {
        return ci::skip_local("wasm32-unknown-unknown target is not installed");
    }
    cargo(&[
        "check",
        "--target",
        "wasm32-unknown-unknown",
        "--no-default-features",
        "--features",
        "web-canvas",
        "--lib",
    ])
}

fn cmd_linux_fb_check() -> Result {
    // The fbdev backend is `cfg(target_os = "linux")` only. Cross-host
    // CI agents (macOS / Windows) skip silently — only the Linux
    // runner exercises the path. Pick the host's own architecture so
    // a separate cross toolchain isn't required.
    if !cfg!(target_os = "linux") {
        return ci::skip_local("Linux framebuffer checks require a Linux host");
    }
    cargo(&[
        "check",
        "--no-default-features",
        "--features",
        "linux-fb",
        "--lib",
    ])?;
    cargo(&[
        "check",
        "-p",
        "gallery",
        "--no-default-features",
        "--features",
        "linux-fb",
        "--example",
        "linux_fb_demo",
    ])
}

fn cmd_tui_check() -> Result {
    cargo(&[
        "clippy",
        "--no-deps",
        "--no-default-features",
        "--features",
        "tui",
        "--lib",
        "--",
        "-D",
        "warnings",
    ])?;
    cargo(&[
        "clippy",
        "--no-deps",
        "--no-default-features",
        "--features",
        "crossterm",
        "--lib",
        "--",
        "-D",
        "warnings",
    ])?;
    cargo(&[
        "check",
        "-p",
        "gallery",
        "--no-default-features",
        "--features",
        "crossterm",
        "--example",
        "tui_showcase",
    ])?;
    cargo(&[
        "test",
        "--features",
        "crossterm",
        "--lib",
        "--",
        "surface::tui",
        "render::font::terminal",
    ])?;
    cargo(&[
        "test",
        "--features",
        "crossterm",
        "--test",
        "mirui_render_text",
        "tui_backend",
    ])?;
    cargo(&[
        "test",
        "--features",
        "crossterm",
        "--test",
        "mirui_events_widgets",
        "--",
        "crossterm_pty",
        "border_box_layout",
        "scrollbar_divider",
        "list_selection_table",
        "popover_split_pane",
        "tree_spinner_recipes",
        "keymap_help_em",
    ])
}

fn cmd_wasm_build() -> Result {
    let web_dir = format!("{}/gallery/web", project_root());
    let status = Command::new("trunk")
        .env("NO_COLOR", "true")
        .args(["build", "--release"])
        .current_dir(&web_dir)
        .status()
        .map_err(|e| format!("trunk not found (install: cargo install --locked trunk): {e}"))?;
    if !status.success() {
        return Err("trunk build exited non-zero".into());
    }
    println!("  → wasm bundle in {web_dir}/dist");
    println!("  → dev server: cd gallery/web && trunk serve");
    Ok(())
}

fn cmd_web_serve() -> Result {
    let web_dir = format!("{}/gallery/web", project_root());
    let status = Command::new("trunk")
        .env("NO_COLOR", "true")
        .arg("serve")
        .current_dir(&web_dir)
        .status()
        .map_err(|e| format!("trunk not found (install: cargo install --locked trunk): {e}"))?;
    if !status.success() {
        return Err("trunk serve exited non-zero".into());
    }
    Ok(())
}

fn cmd_cha() -> Result {
    cha_health()?;
    cha_policy()?;
    cha_analysis()
}

fn cmd_cha_policy() -> Result {
    cha_health()?;
    cha_policy()
}

fn cmd_cha_analysis() -> Result {
    cha_health()?;
    cha_analysis()
}

fn cha_health() -> Result {
    const CHA_VERSION: &str = "cha 1.20.0";

    let version = Command::new("cha")
        .arg("--version")
        .output()
        .map_err(|e| format!("cha {CHA_VERSION} is required: {e}"))?;
    let installed = String::from_utf8_lossy(&version.stdout);
    if !version.status.success() || installed.trim() != CHA_VERSION {
        return Err(format!(
            "cha version mismatch: expected `{CHA_VERSION}`, found `{}`",
            installed.trim()
        )
        .into());
    }

    for (fixture, expected_smell) in [
        (".cha/plugin-src/fixtures/fixed_raw.rs", "fixed-raw-use"),
        (
            ".cha/plugin-src/fixtures/widget_dependency/src/ui/layout/paths.rs",
            "widget-dependency-boundary",
        ),
    ] {
        let mut command = Command::new("cha");
        command
            .args([
                "analyze",
                fixture,
                "--plugin",
                "api-misuse",
                "--format",
                "json",
                "--fail-on",
                "error",
                "--no-cache",
            ])
            .current_dir(project_root());
        let health = ci::timed_output(fixture, &mut command)?;
        let health_stdout = String::from_utf8_lossy(&health.stdout);
        let health_stderr = String::from_utf8_lossy(&health.stderr);
        if health.status.success()
            || !health_stdout.contains(expected_smell)
            || !health_stderr.trim().is_empty()
        {
            return Err(format!(
            "cha api-misuse health check failed closed for {expected_smell}\nstdout:\n{health_stdout}\nstderr:\n{health_stderr}"
        )
        .into());
        }
    }

    Ok(())
}

fn cha_policy() -> Result {
    const POLICY_ROOTS: &[&str] = &[
        "src/",
        "mirx/src/",
        "mirx/tests/",
        "mirui-macros/src/",
        "tests/",
        "gallery/examples/",
        "xtask/src/",
    ];
    let mut policy = Command::new("cha");
    policy.arg("analyze").args(POLICY_ROOTS).args([
        "--plugin",
        "api-misuse",
        "--format",
        "json",
        "--fail-on",
        "error",
        "--no-cache",
    ]);
    let policy = ci::timed_output("repository API policy", policy.current_dir(project_root()))?;
    if !policy.status.success() || !policy.stderr.is_empty() {
        return Err(format!(
            "cha api-misuse policy failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&policy.stdout),
            String::from_utf8_lossy(&policy.stderr)
        )
        .into());
    }

    Ok(())
}

fn cha_analysis() -> Result {
    let general = ci::timed_output(
        "source analysis",
        Command::new("cha")
            .args(["analyze", "src/", "--format", "json", "--no-cache"])
            .current_dir(project_root()),
    )?;
    if !general.status.success() || !general.stderr.is_empty() {
        return Err(format!(
            "cha general analysis failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&general.stdout),
            String::from_utf8_lossy(&general.stderr)
        )
        .into());
    }

    Ok(())
}

fn cmd_build() -> Result {
    cargo(&["build", "--release", "--workspace"])
}

fn cmd_test() -> Result {
    ci::run(
        &[
            "tests-std",
            "contracts-std",
            "tests-linux-fb",
            "contracts-linux-fb",
        ]
        .map(str::to_owned),
    )
}

fn cmd_lint() -> Result {
    cmd_host_clippy()?;
    cmd_riscv_clippy()?;
    cmd_format()
}

fn cmd_host_clippy() -> Result {
    cargo(&[
        "clippy",
        "--workspace",
        "--all-features",
        "--",
        "-D",
        "warnings",
    ])?;
    // Reuse the Linux lint path on cross-host developer machines.
    if !cfg!(target_os = "linux") {
        let installed = Command::new("rustup")
            .args(["target", "list", "--installed"])
            .output()
            .ok()
            .is_some_and(|o| {
                String::from_utf8_lossy(&o.stdout).contains("x86_64-unknown-linux-gnu")
            });
        let has_linux_sysroot = std::env::var_os("PKG_CONFIG_SYSROOT_DIR").is_some()
            || std::env::var_os("PKG_CONFIG_SYSROOT_DIR_x86_64_unknown_linux_gnu").is_some();
        if installed && has_linux_sysroot {
            cargo(&[
                "clippy",
                "--workspace",
                "--all-features",
                "--target",
                "x86_64-unknown-linux-gnu",
                "--",
                "-D",
                "warnings",
            ])?;
        } else if installed {
            cargo(&[
                "clippy",
                "--lib",
                "--no-default-features",
                "--features",
                "default,std,linux-fb,linux-drm",
                "--target",
                "x86_64-unknown-linux-gnu",
                "--",
                "-D",
                "warnings",
            ])?;
            println!(
                "  ⏭ full cross-host linux --all-features clippy skipped (set PKG_CONFIG_SYSROOT_DIR for alsa-sys)"
            );
        } else {
            println!(
                "  ⏭ x86_64-unknown-linux-gnu target not installed, cross-host linux clippy skipped"
            );
        }
    }
    Ok(())
}

fn cmd_riscv_clippy() -> Result {
    let riscv_installed = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .ok()
        .is_some_and(|output| {
            String::from_utf8_lossy(&output.stdout).contains("riscv32imc-unknown-none-elf")
        });
    if riscv_installed {
        cargo(&[
            "clippy",
            "--lib",
            "--no-default-features",
            "-p",
            "mirui-schema",
            "-p",
            "mirui",
            "-p",
            "mirui-pixel-flight",
            "-p",
            "mirui-flux-run",
            "-p",
            "mirui-live",
            "--target",
            "riscv32imc-unknown-none-elf",
            "--",
            "-D",
            "warnings",
        ])?;
        cargo(&[
            "clippy",
            "--lib",
            "--no-default-features",
            "--features",
            "gallery",
            "-p",
            "mirui",
            "--target",
            "riscv32imc-unknown-none-elf",
            "--",
            "-D",
            "warnings",
        ])?;
        cargo(&[
            "clippy",
            "--lib",
            "--no-default-features",
            "--features",
            "builtins",
            "-p",
            "mirvm",
            "--target",
            "riscv32imc-unknown-none-elf",
            "--",
            "-D",
            "warnings",
        ])?;
        cargo(&[
            "clippy",
            "--lib",
            "--no-default-features",
            "--features",
            "device",
            "-p",
            "mirui-live",
            "--target",
            "riscv32imc-unknown-none-elf",
            "--",
            "-D",
            "warnings",
        ])?;
    } else {
        return ci::skip_local("riscv32imc-unknown-none-elf target is not installed");
    }
    Ok(())
}

fn cmd_format() -> Result {
    cargo(&["fmt", "--all", "--check"])?;
    println!("  → xrune-fmt --check Gallery and Playground examples");
    xrune_fmt_check_dir("gallery/examples")?;
    xrune_fmt_check_dir("src/gallery/demos")?;
    xrune_fmt_check_dir("docs/examples/mirvm-playground/src/presets")?;
    Ok(())
}

fn xrune_fmt_bin() -> String {
    std::env::var("XRUNE_FMT_BIN").unwrap_or_else(|_| "xrune-fmt".to_string())
}

fn xrune_fmt_check_dir(dir: &str) -> Result {
    let bin = xrune_fmt_bin();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            xrune_fmt_check_dir(path.to_str().unwrap())?;
        } else if path.extension().is_some_and(|e| e == "rs") {
            let status = std::process::Command::new(&bin)
                .args([path.to_str().unwrap(), "--check"])
                .status()?;
            if !status.success() {
                return Err(format!("xrune-fmt check failed: {}", path.display()).into());
            }
        }
    }
    Ok(())
}

fn cmd_examples() -> Result {
    cargo(&["build", "-p", "gallery", "--examples", "--all-features"])
}

fn cmd_size() -> Result {
    println!("  → building release lib...");
    cargo(&["build", "--release", "--lib"])?;
    let root = project_root();
    let output = Command::new("find")
        .args([
            &format!("{root}/target/release/deps"),
            "-name",
            "libmirui-*.rlib",
        ])
        .output()?;
    let rlib = String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .to_string();
    if rlib.is_empty() {
        println!("  ⚠ could not find rlib");
        return Ok(());
    }
    let output = Command::new("size").arg(&rlib).output()?;
    println!("{}", String::from_utf8_lossy(&output.stdout));
    println!("  rlib: {rlib}");
    let meta = std::fs::metadata(&rlib)?;
    println!("  total rlib size: {} bytes", meta.len());
    Ok(())
}

/// Hot-function size budget. Targets with tight ICache (e.g. 16 KiB
/// integral) miss every frame when a single function exceeds that
/// volume. Budgets here keep the worst offenders under the line
/// after the v0.21.x dispatch_* split.
const SIZE_BUDGETS: &[(&str, &str, &str, usize)] = &[
    ("SwRenderer", "Renderer", "draw", 5 * 1024),
    ("App", "", "run", 8 * 1024),
    ("SwRenderer", "Canvas", "blit", 9 * 1024),
    ("SwRenderer", "", "dispatch_blit_quad", 6 * 1024),
    ("SwRenderer", "", "dispatch_fill", 5 * 1024),
    ("SwRenderer", "", "dispatch_fill_quad", 4 * 1024),
    ("SwRenderer", "", "draw_transformed", 5 * 1024),
];

/// Return true when `sym` is an inherent / trait impl symbol whose
/// outer impl block matches `struct_name` and (when non-empty)
/// `trait_name`. Bare free fns (no `<...>`) match when trait_name is
/// empty and the struct_name appears in the path.
///
/// Examples (trait_name = ""):
///   `<App<X<Y>>>::run`              → struct_name "App"        ✓
///   `<SwRenderer>::dispatch_fill`   → struct_name "SwRenderer" ✓
///   `<X as Y>::z`                   → trait_name="" rejects (it's a trait impl)
///
/// Examples (trait_name = "Renderer"):
///   `<SwRenderer as Renderer>::draw`     → ✓
///   `<SwRenderer as Canvas>::blit`       → trait_name "Renderer" rejects
fn matches_outer_block(sym: &str, struct_name: &str, trait_name: &str) -> bool {
    // Find the outermost `<` that closes with `>::` somewhere later.
    if !sym.starts_with('<') {
        // Bare path like `mirui::app::run`.
        return trait_name.is_empty() && sym.contains(struct_name);
    }
    // Walk forward tracking depth. We want the position of the `>` that
    // closes the very first `<`.
    let bytes = sym.as_bytes();
    let mut depth: i32 = 0;
    let mut close_idx: Option<usize> = None;
    for (i, b) in bytes.iter().enumerate() {
        match *b {
            b'<' => depth += 1,
            b'>' => {
                depth -= 1;
                if depth == 0 {
                    close_idx = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close_idx = match close_idx {
        Some(i) => i,
        None => return false,
    };
    // The block is sym[1..close_idx]. Check it contains struct_name.
    let block = &sym[1..close_idx];

    // Find ` as ` only at depth 1 inside the block. Walk the block
    // tracking depth; at depth 0 a literal " as " separates struct
    // from trait.
    let mut d = 0i32;
    let mut as_pos: Option<usize> = None;
    let bb = block.as_bytes();
    let mut i = 0;
    while i < bb.len() {
        match bb[i] {
            b'<' => d += 1,
            b'>' => d -= 1,
            b' ' if d == 0 && i + 4 <= bb.len() && &block[i..i + 4] == " as " => {
                as_pos = Some(i);
                break;
            }
            _ => {}
        }
        i += 1;
    }

    if trait_name.is_empty() {
        // Inherent impl: must have NO ` as ` at depth 0.
        as_pos.is_none() && block.contains(struct_name)
    } else {
        // Trait impl: must have ` as ` at depth 0; struct on left,
        // trait on right.
        let pos = match as_pos {
            Some(p) => p,
            None => return false,
        };
        let lhs = &block[..pos];
        let rhs = &block[pos + 4..];
        lhs.contains(struct_name) && rhs.contains(trait_name)
    }
}

fn cmd_size_gate(binary: Option<&str>) -> Result {
    let binary = match binary {
        Some(b) => b.to_string(),
        None => {
            return Err("usage: cargo xtask size-gate <path/to/elf-binary>\n\n\
             Pass any cross-built embedded ELF; size-gate reads symbols\n\
             with rust-nm and checks hot SwRenderer / App functions\n\
             against ICache-friendly budgets."
                .into());
        }
    };
    if !std::path::Path::new(&binary).exists() {
        return Err(format!("binary not found: {binary}").into());
    }

    println!("  → reading symbols from {binary}");
    let output = Command::new("rust-nm")
        .args(["--demangle", "--print-size", "--size-sort", "-r", &binary])
        .output()
        .map_err(|e| format!("rust-nm failed (is rustup llvm-tools installed?): {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "rust-nm exited non-zero:\n{}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let nm_output = String::from_utf8_lossy(&output.stdout);

    let mut violations = Vec::new();
    let mut hits = Vec::new();

    for (struct_name, trait_name, fn_name, budget) in SIZE_BUDGETS {
        // Generic instantiations stick `::<T1, T2, ...>` after the
        // fn name. Strip those and check the remaining path ends in
        // `::fn_name`.
        let suffix = format!("::{fn_name}");

        let mut best: Option<(String, usize)> = None;
        for line in nm_output.lines() {
            // rust-nm format with --demangle: "addr size T <demangled>"
            let parts: Vec<&str> = line.splitn(4, ' ').collect();
            if parts.len() < 4 {
                continue;
            }
            let size = match usize::from_str_radix(parts[1], 16) {
                Ok(s) => s,
                Err(_) => continue,
            };
            let sym = parts[3];

            // Strip trailing generic instantiation `::<...>` so we can
            // match against `::fn_name` at the end.
            let core = match sym.rfind("::<") {
                Some(idx) if sym[idx..].ends_with('>') => &sym[..idx],
                _ => sym,
            };
            if !core.ends_with(&suffix) {
                continue;
            }

            // Inherent impl `<...struct...>::fn` has no ` as ` between
            // the impl-target's outermost `<` and the matching `>::`.
            // Trait impl `<...struct as ...trait>::fn` has ` as `.
            //
            // Split: find the outermost balanced `<...>::` that ends
            // before fn_name. Then check whether ` as ` appears at
            // depth-1 of that block.
            let matches_prefix = matches_outer_block(core, struct_name, trait_name);
            if !matches_prefix {
                continue;
            }

            if best.as_ref().is_none_or(|(_, s)| size > *s) {
                best = Some((sym.to_string(), size));
            }
        }
        let label = if trait_name.is_empty() {
            format!("{struct_name}::{fn_name}")
        } else {
            format!("<{struct_name} as {trait_name}>::{fn_name}")
        };
        match best {
            Some((sym, size)) => {
                let kib = size as f64 / 1024.0;
                let budget_kib = *budget as f64 / 1024.0;
                if size > *budget {
                    violations.push(format!(
                        "  ❌ {label}\n      size {size} B ({kib:.1} KiB) > budget {budget} B ({budget_kib:.1} KiB)\n      sym: {sym}"
                    ));
                } else {
                    hits.push(format!(
                        "  ✅ {label}: {size} B ({kib:.1} KiB) ≤ {budget} B ({budget_kib:.1} KiB)"
                    ));
                }
            }
            None => {
                hits.push(format!(
                    "  ⏭  {label}: not found (skipping — only relevant if SwRenderer is used)"
                ));
            }
        }
    }

    for line in &hits {
        println!("{line}");
    }
    if !violations.is_empty() {
        println!();
        for v in &violations {
            eprintln!("{v}");
        }
        return Err(format!(
            "{} hot function(s) exceed ICache budget. \
             See .local/specs/icache-perf-budget for context.",
            violations.len()
        )
        .into());
    }

    println!(
        "\n  ✅ all {} hot functions within ICache budget",
        SIZE_BUDGETS.len()
    );
    Ok(())
}

fn cmd_bump(level: &str) -> Result {
    if !matches!(level, "major" | "minor" | "patch") {
        return Err("usage: cargo xtask bump <major|minor|patch>".into());
    }
    let root = project_root();
    let current = read_version(&root)?;
    let next = bump_version(&current, level)?;
    println!("  → bumping {current} → {next}");

    // 1. [package].version in workspace members and explicitly versioned
    //    auxiliary crates. Never recurse through local experiments or vendored
    //    source trees: those manifests own unrelated package versions.
    for toml in versioned_cargo_tomls(&root)? {
        if rewrite_version(&toml, &next)? {
            println!("  → updated {toml}");
        }
    }

    // 2. Internal dependency pins on workspace crates. Workspace path
    //    deps still need a version pin for cargo publish; the root
    //    Cargo.toml carries `mirui-macros = { version = "X.Y.Z", path = ... }`
    //    and that string has to track the bumped [package].version.
    let workspace_deps = [
        "mirui-schema",
        "miril",
        "mirui-macros",
        "mirx",
        "mirui",
        "mirvm",
        "mircc",
        "mirui-asset-viewport",
        "mirui-sprite-stack",
        "mirui-live",
    ];
    let cargo_toml_paths = [
        format!("{root}/Cargo.toml"),
        format!("{root}/miril/Cargo.toml"),
        format!("{root}/mirui-macros/Cargo.toml"),
        format!("{root}/mirvm/Cargo.toml"),
        format!("{root}/mircc/Cargo.toml"),
        format!("{root}/gallery/Cargo.toml"),
        format!("{root}/extensions/asset-viewport/Cargo.toml"),
        format!("{root}/extensions/sprite-stack/Cargo.toml"),
        format!("{root}/extensions/live/Cargo.toml"),
    ];
    for cargo_toml in &cargo_toml_paths {
        for dep in &workspace_deps {
            if patch_dep_version(cargo_toml, dep, &next)? {
                println!("  → updated {dep} pin in {cargo_toml}");
            }
        }
    }

    // 3. User-facing docs that show `mirui = { version = "X.Y", ... }`.
    //    Pin only major.minor so the literal matches what users
    //    typically write (cargo's caret semantics pull patches
    //    automatically).
    let parts: Vec<&str> = next.split('.').collect();
    if parts.len() >= 2 {
        let next_minor = format!("{}.{}", parts[0], parts[1]);
        let doc_paths = [
            format!("{root}/README.md"),
            format!("{root}/README.zh-CN.md"),
            format!("{root}/docs/en/quickstart.md"),
            format!("{root}/docs/zh/quickstart.md"),
            format!("{root}/docs/en/logging-features.md"),
            format!("{root}/docs/zh/logging-features.md"),
            format!("{root}/src/lib.rs"),
        ];
        for doc in &doc_paths {
            if !std::path::Path::new(doc).exists() {
                continue;
            }
            if patch_mirui_doc_literal(doc, &next_minor)? {
                println!("  → updated mirui pin literals in {doc}");
            }
        }
    }

    println!("  ✅ version bumped to {next}");
    println!("  → run: git add -p && git commit -m \"🔖: bump to {next}\"");
    Ok(())
}

/// Returns whether a TOML table header opens a dependency section.
fn is_dependency_section_header(trimmed: &str) -> bool {
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return false;
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    inner == "dependencies"
        || inner == "dev-dependencies"
        || inner == "build-dependencies"
        || inner.ends_with(".dependencies")
        || inner.ends_with(".dev-dependencies")
        || inner.ends_with(".build-dependencies")
}

/// Find the byte index of the `=` following an exact `version` key inside an inline TOML table,
/// ignoring quoted string literals (so `path = "../version-foo"` is never misidentified).
fn find_inline_version_eq(table: &str) -> Option<usize> {
    let bytes = table.as_bytes();
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_string = true;
            i += 1;
            continue;
        }
        if table[i..].starts_with("version") {
            let left_ok = i == 0 || matches!(bytes[i - 1], b'{' | b',' | b' ' | b'\t');
            let after_kw = i + "version".len();
            if left_ok {
                let mut j = after_kw;
                while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'=' {
                    return Some(j);
                }
            }
        }
        i += 1;
    }
    None
}

/// In `[dependencies]` (or any nested dependency table) find a line
/// like `<dep_name> = { version = "X.Y.Z", ... }` or `<dep_name> = "X.Y.Z"`
/// and rewrite the version quoted string to `next`. Path-only or
/// git-only deps without a `version = "..."` field are left alone.
/// Returns whether the file changed.
fn patch_dep_version(path: &str, dep_name: &str, next: &str) -> Result<bool> {
    let Ok(content) = std::fs::read_to_string(path) else {
        return Ok(false);
    };
    let mut in_dep_section = false;
    let mut changed = false;
    let updated: Vec<String> = content
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                in_dep_section = is_dependency_section_header(trimmed);
                return line.to_string();
            }
            if !in_dep_section || trimmed.starts_with('#') {
                return line.to_string();
            }
            let trimmed = line.trim_start();
            // First whitespace-or-`=`-delimited token must be the exact dep
            // name to avoid misfiring on e.g. `mirui-macros-foo = ...`.
            let token_break = trimmed
                .find(|c: char| c.is_whitespace() || c == '=')
                .unwrap_or(trimmed.len());
            if &trimmed[..token_break] != dep_name {
                return line.to_string();
            }
            // Two acceptable forms after the `=`:
            //   1. `<dep> = "X.Y.Z"`                   — only quoted is the version
            //   2. `<dep> = { version = "X.Y.Z", ... }` — version inside an inline table
            // Form 3 (`<dep> = { path = "..." }` with no version) must
            // be left alone; rewriting the first quoted there would
            // clobber the path.
            let Some(eq_idx) = line.find('=') else {
                return line.to_string();
            };
            let after_eq = &line[eq_idx + 1..];
            let after_eq_trim = after_eq.trim_start();
            let replaced = if after_eq_trim.starts_with('"') {
                replace_first_quoted_after(line, eq_idx + 1, next)
            } else if after_eq_trim.starts_with('{') {
                find_inline_version_eq(after_eq).and_then(|rel_eq| {
                    let abs_eq = eq_idx + 1 + rel_eq;
                    let rhs = line[abs_eq + 1..].trim_start();
                    if rhs.starts_with('"') {
                        replace_first_quoted_after(line, abs_eq + 1, next)
                    } else {
                        None
                    }
                })
            } else {
                None
            };
            match replaced {
                Some(new_line) if new_line != line => {
                    changed = true;
                    new_line
                }
                _ => line.to_string(),
            }
        })
        .collect();
    if !changed {
        return Ok(false);
    }
    std::fs::write(path, updated.join("\n") + "\n")?;
    Ok(true)
}

/// In docs (markdown or Rust source comments) find every line that
/// pins mirui via `mirui = { version = "X.Y" ... }` or `mirui = "X.Y"`
/// and rewrite the first quoted string to `next_minor`. Skips lines
/// referencing other crates (e.g. `mirui-macros = ...`).
fn patch_mirui_doc_literal(path: &str, next_minor: &str) -> Result<bool> {
    let content = std::fs::read_to_string(path)?;
    let mut changed = false;
    let updated: Vec<String> = content
        .lines()
        .map(|line| {
            // Find a `mirui` token in the line followed by `=` (toml
            // dependency form). Match either bare `mirui = ...` or
            // commented-out `//! mirui = ...` / `# mirui = ...`.
            let pos = match find_mirui_pin_position(line) {
                Some(p) => p,
                None => return line.to_string(),
            };
            // The first `"..."` after `pos` is the version literal.
            if let Some(replaced) = replace_first_quoted_after(line, pos, next_minor) {
                if replaced != line {
                    changed = true;
                }
                return replaced;
            }
            line.to_string()
        })
        .collect();
    if !changed {
        return Ok(false);
    }
    std::fs::write(path, updated.join("\n") + "\n")?;
    Ok(true)
}

/// Look for a `mirui` identifier followed (after optional whitespace) by
/// `=`, with a non-identifier character (or start of line) on its left
/// so that `mirui-macros = ...` is excluded. Returns the byte index of
/// the `m` in `mirui`.
fn find_mirui_pin_position(line: &str) -> Option<usize> {
    let mut start = 0;
    while let Some(rel) = line[start..].find("mirui") {
        let abs = start + rel;
        // Left boundary: start of line or non-ident char.
        let left_ok = abs == 0
            || !line.as_bytes()[abs - 1].is_ascii_alphanumeric()
                && line.as_bytes()[abs - 1] != b'_';
        // Right boundary: char immediately after "mirui" must be
        // whitespace or `=` (so `mirui-macros` and `miruix` are ruled out).
        let after_idx = abs + "mirui".len();
        let right_ok = line[after_idx..]
            .chars()
            .next()
            .is_some_and(|c| c.is_whitespace() || c == '=');
        if !(left_ok && right_ok) {
            start = abs + 1;
            continue;
        }
        // Verify the line actually pins a version: `mirui` must be
        // immediately followed (after optional whitespace) by `=`, with
        // a quoted string somewhere after.
        let rest = &line[after_idx..];
        let trimmed = rest.trim_start();
        if !trimmed.starts_with('=') || !trimmed.contains('"') {
            start = abs + 1;
            continue;
        }
        return Some(abs);
    }
    None
}

fn replace_first_quoted_after(line: &str, from: usize, new: &str) -> Option<String> {
    let start = line[from..].find('"')? + from;
    let end = line[start + 1..].find('"')?;
    Some(format!(
        "{}\"{new}\"{}",
        &line[..start],
        &line[start + 1 + end + 1..]
    ))
}

const PUBLISHABLE_CRATES: &[(&str, &str)] = &[
    ("mirx", "mirx"),
    ("mirui-schema", "mirui-schema"),
    ("miril", "miril"),
    ("mirui-macros", "mirui-macros"),
    ("mirui", "."),
    ("mirvm", "mirvm"),
    ("mirui-asset-viewport", "extensions/asset-viewport"),
    ("mirui-sprite-stack", "extensions/sprite-stack"),
    ("mirui-live", "extensions/live"),
    ("mircc", "mircc"),
];

const BUNDLED_ASSET_COPIES: &[(&str, &str)] = &[(
    "src/gallery/demos/assets/ui_geist.mirx",
    "mircc/assets/ui_geist.mirx",
)];

fn is_retryable_crates_io_error(stderr: &str) -> bool {
    stderr.contains("no matching package named")
        || stderr.contains("failed to select a version")
        || stderr.contains("429 Too Many Requests")
        || stderr.contains("got 408")
        || stderr.contains("got 500")
        || stderr.contains("got 502")
        || stderr.contains("got 503")
        || stderr.contains("got 504")
        || stderr.contains("408 Request Timeout")
        || stderr.contains("502 Bad Gateway")
        || stderr.contains("503 Service Unavailable")
        || stderr.contains("504 Gateway Timeout")
        || stderr.contains("connection reset")
        || stderr.contains("connection closed")
        || stderr.contains("unexpected end of file")
        || stderr.contains("timed out")
        || stderr.contains("Timeout was reached")
        || stderr.contains("Operation too slow")
}

fn normalize_path(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::{Component, PathBuf};
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    normalized.components().next_back(),
                    None | Some(Component::ParentDir)
                ) {
                    normalized.pop();
                } else {
                    normalized.push(component);
                }
            }
            other => normalized.push(other),
        }
    }
    normalized
}

fn collect_include_macro_paths(stream: proc_macro2::TokenStream, out: &mut Vec<String>) {
    use proc_macro2::TokenTree;
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut i = 0;
    while i < tokens.len() {
        if let TokenTree::Ident(ident) = &tokens[i]
            && (ident == "include_bytes" || ident == "include_str")
            && let Some(TokenTree::Punct(bang)) = tokens.get(i + 1)
            && bang.as_char() == '!'
            && let Some(TokenTree::Group(group)) = tokens.get(i + 2)
        {
            if let Ok(lit) = syn::parse2::<syn::LitStr>(group.stream()) {
                out.push(lit.value());
            }
            i += 3;
            continue;
        }
        if let TokenTree::Group(group) = &tokens[i] {
            collect_include_macro_paths(group.stream(), out);
        }
        i += 1;
    }
}

fn extract_include_macro_paths(source: &str) -> Vec<String> {
    let Ok(stream) = source.parse::<proc_macro2::TokenStream>() else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    collect_include_macro_paths(stream, &mut paths);
    paths
}

fn collect_rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) -> Result {
    if !dir.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_rs_files(&path, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
    Ok(())
}

fn check_crate_src_includes(
    crate_name: &str,
    crate_root: &std::path::Path,
) -> std::result::Result<(), Vec<String>> {
    let normalized_root = normalize_path(crate_root);
    let mut rs_files = Vec::new();
    if let Err(err) = collect_rs_files(&normalized_root.join("src"), &mut rs_files) {
        return Err(vec![format!("{crate_name}: failed to walk src/: {err}")]);
    }
    let mut violations = Vec::new();
    for file in rs_files {
        let Ok(content) = std::fs::read_to_string(&file) else {
            violations.push(format!("{crate_name}: failed to read {}", file.display()));
            continue;
        };
        let parent = file.parent().unwrap_or(&normalized_root);
        for rel in extract_include_macro_paths(&content) {
            let resolved = normalize_path(&parent.join(&rel));
            if !resolved.starts_with(&normalized_root) {
                violations.push(format!(
                    "{crate_name}: {} includes `{rel}` which escapes crate root {}",
                    file.display(),
                    normalized_root.display()
                ));
            } else if !resolved.exists() {
                violations.push(format!(
                    "{crate_name}: {} includes missing file `{rel}` ({})",
                    file.display(),
                    resolved.display()
                ));
            }
        }
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

fn check_publishable_crates_self_contained(
    workspace_root: &std::path::Path,
) -> std::result::Result<(), Vec<String>> {
    let mut violations = Vec::new();
    for &(crate_name, rel_dir) in PUBLISHABLE_CRATES {
        let crate_root = if rel_dir == "." {
            workspace_root.to_path_buf()
        } else {
            workspace_root.join(rel_dir)
        };
        if let Err(mut crate_violations) = check_crate_src_includes(crate_name, &crate_root) {
            violations.append(&mut crate_violations);
        }
    }
    for &(canonical, copy) in BUNDLED_ASSET_COPIES {
        let canonical_path = workspace_root.join(canonical);
        let copy_path = workspace_root.join(copy);
        match (std::fs::read(&canonical_path), std::fs::read(&copy_path)) {
            (Ok(a), Ok(b)) if a == b => {}
            (Ok(_), Ok(_)) => violations.push(format!(
                "bundled asset `{copy}` differs from canonical `{canonical}`"
            )),
            (Err(err), _) => {
                violations.push(format!("failed to read canonical `{canonical}`: {err}"))
            }
            (_, Err(err)) => violations.push(format!("failed to read bundled `{copy}`: {err}")),
        }
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

fn cmd_publish(dry_run: bool) -> Result {
    let root = project_root();
    let output = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&root)
        .output()?;
    if !output.stdout.is_empty() {
        return Err("working tree not clean".into());
    }
    if let Err(violations) = check_publishable_crates_self_contained(std::path::Path::new(&root)) {
        return Err(format!(
            "publishable crate packaging check failed:\n  - {}",
            violations.join("\n  - ")
        )
        .into());
    }

    const MAX_INDEX_RETRIES: u32 = 8;

    for &(package, _) in PUBLISHABLE_CRATES {
        let mut args = vec![
            "publish",
            "-p",
            package,
            "--no-verify",
            "--registry",
            "crates-io",
        ];
        if dry_run {
            args.push("--dry-run");
        }
        let mut attempt = 0u32;
        loop {
            match cargo_capture(&args) {
                Ok(()) => {
                    let verb = if dry_run { "dry-run" } else { "published" };
                    println!("  ✅ {verb} {package}");
                    break;
                }
                // Re-running after a mid-release failure shouldn't crash here.
                // cargo's wording also covers patch releases that don't bump
                // mirui-macros: the unchanged version is already on the index.
                Err(e)
                    if {
                        let msg = e.to_string();
                        msg.contains("already uploaded") || msg.contains("already exists")
                    } =>
                {
                    println!("  ⏭  {package} already on crates.io, skipping");
                    break;
                }
                Err(e)
                    if !dry_run
                        && attempt < MAX_INDEX_RETRIES
                        && is_retryable_crates_io_error(&e.to_string()) =>
                {
                    attempt += 1;
                    let wait_secs = (attempt * 5).min(30);
                    println!(
                        "  ⏳ transient crates.io error for {package}; retrying in {wait_secs}s ({attempt}/{MAX_INDEX_RETRIES})..."
                    );
                    std::thread::sleep(std::time::Duration::from_secs(u64::from(wait_secs)));
                }
                Err(e) => return Err(e),
            }
        }
    }
    Ok(())
}

fn cargo_capture(args: &[&str]) -> Result {
    let output = Command::new("cargo").args(args).output()?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    eprint!("{stderr}");
    Err(stderr.into_owned().into())
}

fn check_dist_generated(root: &str) -> Result {
    if !std::path::Path::new(root)
        .join("dist-workspace.toml")
        .exists()
    {
        return Ok(());
    }
    match Command::new("dist")
        .args(["generate", "--check"])
        .current_dir(root)
        .status()
    {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!(
            "dist generate --check failed (exit {status}); run `dist generate` or fix binary definitions before releasing"
        )
        .into()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("  ⚠ `dist` CLI not installed; skipping local cargo-dist freshness check");
            Ok(())
        }
        Err(err) => Err(format!("failed to execute `dist generate --check`: {err}").into()),
    }
}

fn cmd_release() -> Result {
    println!("  → checking automated test layout (R1–R7)...");
    test_layout::check()?;
    let root = project_root();
    println!("  → checking cargo-dist generated files...");
    check_dist_generated(&root)?;
    let output = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&root)
        .output()?;
    if !output.stdout.is_empty() {
        return Err("working tree not clean".into());
    }
    let branch = Command::new("git")
        .args(["branch", "--show-current"])
        .current_dir(&root)
        .output()?;
    if !branch.status.success() {
        return Err("git branch --show-current failed".into());
    }
    verify_release_branch(String::from_utf8_lossy(&branch.stdout).trim())?;
    let release_head = current_git_head(&root)?;

    let version = read_version(&root)?;
    let tag = format!("v{version}");
    println!("  → releasing {tag}");

    run_cmd("git", &["push", "origin", "main"])?;

    println!("  → waiting for release workflows...");
    wait_for_release_workflows(&root, &release_head)?;
    verify_release_head(&release_head, &current_git_head(&root)?)?;

    // Read both tag states before mutating either repository.
    let local_tag_ref = format!("{tag}^{{commit}}");
    let tag_sha = Command::new("git")
        .args(["rev-parse", "--verify", "--quiet", &local_tag_ref])
        .current_dir(&root)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let remote_tag_ref = format!("refs/tags/{tag}");
    let remote_peeled_ref = format!("{remote_tag_ref}^{{}}");
    let remote_tag = Command::new("git")
        .args([
            "ls-remote",
            "--tags",
            "origin",
            &remote_tag_ref,
            &remote_peeled_ref,
        ])
        .current_dir(&root)
        .output()?;
    if !remote_tag.status.success() {
        return Err(format!(
            "git ls-remote failed: {}",
            String::from_utf8_lossy(&remote_tag.stderr).trim()
        )
        .into());
    }
    let remote_tag = parse_remote_tag_sha(&remote_tag.stdout, &remote_tag_ref, &remote_peeled_ref);
    match verify_remote_tag(&tag, &release_head, remote_tag.as_deref())? {
        RemoteTagState::Missing => {
            if !verify_local_tag(&tag, &release_head, &tag_sha)? {
                run_cmd("git", &["tag", &tag, &release_head])?;
            } else {
                println!("  → tag {tag} already at release HEAD");
            }
            run_cmd("git", &["push", "origin", &tag])?;
        }
        RemoteTagState::AtHead => {
            verify_local_tag(&tag, &release_head, &tag_sha)?;
            println!("  → tag {tag} already on origin at release HEAD, skip");
        }
    }

    // Pushing the tag triggers `.github/workflows/release.yml` (cargo-dist),
    // which builds cross-platform `mircc` archives/installers, creates the
    // GitHub Release with notes from CHANGELOG.md, and updates the Homebrew tap.
    println!(
        "  → tag {tag} pushed; GitHub Release, mircc binaries & Homebrew tap will publish via release.yml"
    );

    println!("  → publishing to crates.io...");
    cmd_publish(false)?;

    println!("  → bumping mirui-templates pins...");
    if let Err(e) = cmd_templates_bump() {
        eprintln!("  ⚠ templates-bump failed (non-fatal): {e}");
    }

    println!("  → waiting for release.yml to publish GitHub Release {tag}...");
    wait_for_tag_release_workflow(&root, &release_head, &tag).map_err(|e| {
        format!("{tag} is published on crates.io; release.yml did not complete: {e}")
    })?;

    println!("  → publishing the versioned manual...");
    run_cmd(
        "node",
        &["docs/scripts/site.mjs", "promote", &version, &release_head],
    )
    .map_err(|e| format!("{tag} is published on crates.io; the manual is pending: {e}"))?;

    println!("\n  🎉 released {tag}!");
    Ok(())
}

fn verify_release_branch(branch: &str) -> std::result::Result<(), String> {
    if branch == "main" {
        Ok(())
    } else {
        let branch = if branch.is_empty() {
            "detached HEAD"
        } else {
            branch
        };
        Err(format!(
            "release must run from main; current branch is {branch}"
        ))
    }
}

fn current_git_head(root: &str) -> Result<String> {
    let head = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()?;
    if !head.status.success() {
        return Err("git rev-parse HEAD failed".into());
    }
    Ok(String::from_utf8_lossy(&head.stdout).trim().to_string())
}

fn verify_release_head(expected: &str, current: &str) -> std::result::Result<(), String> {
    if current == expected {
        Ok(())
    } else {
        Err(format!(
            "HEAD changed during release workflow wait: expected {expected}, found {current}"
        ))
    }
}

const RELEASE_WORKFLOW_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(35 * 60);
const RELEASE_WORKFLOW_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(15);

#[derive(Clone, Copy)]
struct ReleaseWorkflow {
    file: &'static str,
    label: &'static str,
    /// Whether every push is expected to create an exact-head run.
    required_run: bool,
}

const RELEASE_WORKFLOWS: [ReleaseWorkflow; 3] = [
    ReleaseWorkflow {
        file: "ci.yml",
        label: "CI",
        required_run: true,
    },
    ReleaseWorkflow {
        file: "pages.yml",
        label: "Pages",
        required_run: true,
    },
    ReleaseWorkflow {
        file: "nuttx-check.yml",
        label: "NuttX target check",
        required_run: false,
    },
];

const TAG_RELEASE_WORKFLOWS: [ReleaseWorkflow; 1] = [ReleaseWorkflow {
    file: "release.yml",
    label: "Release (cargo-dist)",
    required_run: true,
}];

#[derive(Clone, Debug, PartialEq, Eq)]
struct WorkflowRun {
    status: String,
    conclusion: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct WorkflowProgress {
    complete: bool,
}

fn wait_for_release_workflows(root: &str, head: &str) -> Result {
    wait_for_workflows(root, head, "main", &RELEASE_WORKFLOWS)
}

fn wait_for_tag_release_workflow(root: &str, head: &str, tag: &str) -> Result {
    wait_for_workflows(root, head, tag, &TAG_RELEASE_WORKFLOWS)
}

fn wait_for_workflows(
    root: &str,
    head: &str,
    git_ref: &str,
    workflows: &[ReleaseWorkflow],
) -> Result {
    let start = std::time::Instant::now();
    let mut progress = vec![WorkflowProgress::default(); workflows.len()];

    loop {
        let observations = workflows
            .iter()
            .map(|workflow| query_workflow_run(root, head, git_ref, workflow.file))
            .collect::<Result<Vec<_>>>()?;
        let was_complete: Vec<bool> = progress.iter().map(|item| item.complete).collect();
        if update_workflow_progress(workflows, &mut progress, &observations)? {
            for (index, workflow) in workflows.iter().enumerate() {
                if !was_complete[index] && progress[index].complete && observations[index].is_some()
                {
                    println!("  ✅ {} passed", workflow.label);
                }
            }
            return Ok(());
        }
        for (index, workflow) in workflows.iter().enumerate() {
            if !was_complete[index] && progress[index].complete && observations[index].is_some() {
                println!("  ✅ {} passed", workflow.label);
            } else if let Some(run) = &observations[index]
                && !progress[index].complete
            {
                println!("    {}: {}...", workflow.label, run.status);
            }
        }

        if start.elapsed() >= RELEASE_WORKFLOW_TIMEOUT {
            let pending = workflows
                .iter()
                .enumerate()
                .filter(|(index, _)| !progress[*index].complete)
                .map(|(_, workflow)| workflow.label)
                .collect::<Vec<_>>()
                .join(", ");
            let mins = RELEASE_WORKFLOW_TIMEOUT.as_secs() / 60;
            return Err(format!("release workflow timeout ({mins} min): {pending}").into());
        }
        std::thread::sleep(RELEASE_WORKFLOW_POLL_INTERVAL);
    }
}

fn query_workflow_run(
    root: &str,
    head: &str,
    git_ref: &str,
    workflow: &str,
) -> Result<Option<WorkflowRun>> {
    let output = Command::new("gh")
        .args(workflow_run_list_args_for_ref(head, git_ref, workflow))
        .current_dir(root)
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "gh run list failed for {workflow}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    parse_workflow_run(&output.stdout)
}

#[cfg(test)]
fn workflow_run_list_args<'a>(head: &'a str, workflow: &'a str) -> [&'a str; 14] {
    workflow_run_list_args_for_ref(head, "main", workflow)
}

fn workflow_run_list_args_for_ref<'a>(
    head: &'a str,
    git_ref: &'a str,
    workflow: &'a str,
) -> [&'a str; 14] {
    [
        "run",
        "list",
        "--workflow",
        workflow,
        "--branch",
        git_ref,
        "--event",
        "push",
        "--commit",
        head,
        "--limit",
        "1",
        "--json",
        "status,conclusion",
    ]
}

fn parse_workflow_run(bytes: &[u8]) -> Result<Option<WorkflowRun>> {
    let runs: serde_json::Value = serde_json::from_slice(bytes)?;
    let Some(run) = runs.as_array().and_then(|runs| runs.first()) else {
        return Ok(None);
    };
    Ok(Some(WorkflowRun {
        status: run["status"].as_str().unwrap_or_default().to_string(),
        conclusion: run["conclusion"].as_str().unwrap_or_default().to_string(),
    }))
}

fn update_workflow_progress(
    workflows: &[ReleaseWorkflow],
    progress: &mut [WorkflowProgress],
    observations: &[Option<WorkflowRun>],
) -> std::result::Result<bool, String> {
    for (index, observation) in observations.iter().enumerate() {
        let Some(run) = observation else {
            progress[index].complete = !workflows[index].required_run;
            continue;
        };
        if run.status != "completed" {
            progress[index].complete = false;
            continue;
        }
        if run.conclusion != "success" {
            return Err(format!(
                "{} failed: {}",
                workflows[index].label, run.conclusion
            ));
        }
        progress[index].complete = true;
    }

    Ok(progress.iter().all(|item| item.complete))
}

fn parse_remote_tag_sha(bytes: &[u8], direct_ref: &str, peeled_ref: &str) -> Option<String> {
    let mut direct = None;
    let mut peeled = None;
    for line in String::from_utf8_lossy(bytes).lines() {
        let mut fields = line.split_whitespace();
        let (Some(sha), Some(reference)) = (fields.next(), fields.next()) else {
            continue;
        };
        if reference == peeled_ref {
            peeled = Some(sha.to_string());
        } else if reference == direct_ref {
            direct = Some(sha.to_string());
        }
    }
    peeled.or(direct)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RemoteTagState {
    Missing,
    AtHead,
}

fn verify_remote_tag(
    tag: &str,
    head: &str,
    remote_sha: Option<&str>,
) -> std::result::Result<RemoteTagState, String> {
    match remote_sha {
        None => Ok(RemoteTagState::Missing),
        Some(remote_sha) if remote_sha == head => Ok(RemoteTagState::AtHead),
        Some(remote_sha) => Err(format!(
            "remote tag {tag} points at {remote_sha}, not HEAD {head}"
        )),
    }
}

fn verify_local_tag(tag: &str, head: &str, local_sha: &str) -> std::result::Result<bool, String> {
    if local_sha.is_empty() {
        Ok(false)
    } else if local_sha == head {
        Ok(true)
    } else {
        Err(format!(
            "local tag {tag} points at {local_sha}, not release HEAD {head}"
        ))
    }
}

// --- helpers ---

fn project_root() -> String {
    std::env::var("CARGO_MANIFEST_DIR")
        .map(|d| {
            std::path::Path::new(&d)
                .parent()
                .unwrap()
                .to_string_lossy()
                .to_string()
        })
        .unwrap_or_else(|_| ".".to_string())
}

fn cargo(args: &[&str]) -> Result {
    run_cmd("cargo", args)
}

pub(crate) fn run_cmd(cmd: &str, args: &[&str]) -> Result {
    println!("  → {cmd} {}", args.join(" "));
    let status = Command::new(cmd)
        .args(args)
        .current_dir(project_root())
        .status()
        .map_err(|e| format!("failed to run {cmd}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{cmd} {} failed", args.join(" ")).into())
    }
}

fn read_version(root: &str) -> Result<String> {
    let content = std::fs::read_to_string(format!("{root}/Cargo.toml"))?;
    content
        .lines()
        .find(|l| l.trim().starts_with("version =") && !l.contains("workspace"))
        .and_then(|l| l.split('"').nth(1))
        .map(|s| s.to_string())
        .ok_or_else(|| "could not find version".into())
}

fn versioned_cargo_tomls(root: &str) -> Result<Vec<String>> {
    let output = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(root)
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }

    let mut manifests = workspace_manifests_from_metadata(&output.stdout)?;
    for relative in AUXILIARY_VERSIONED_MANIFESTS {
        let path = std::path::Path::new(root).join(relative);
        if path.is_file() {
            manifests.push(path.to_string_lossy().into_owned());
        }
    }
    manifests.sort();
    manifests.dedup();
    Ok(manifests)
}

fn workspace_manifests_from_metadata(bytes: &[u8]) -> Result<Vec<String>> {
    let metadata: serde_json::Value = serde_json::from_slice(bytes)?;
    let members = metadata["workspace_members"]
        .as_array()
        .ok_or("cargo metadata omitted workspace_members")?;
    let packages = metadata["packages"]
        .as_array()
        .ok_or("cargo metadata omitted packages")?;

    let mut manifests = Vec::with_capacity(members.len());
    for member in members {
        let id = member
            .as_str()
            .ok_or("cargo metadata workspace member is not a string")?;
        let package = packages
            .iter()
            .find(|package| package["id"].as_str() == Some(id))
            .ok_or_else(|| format!("cargo metadata omitted workspace package {id}"))?;
        let manifest = package["manifest_path"]
            .as_str()
            .ok_or_else(|| format!("cargo metadata package {id} omitted manifest_path"))?;
        manifests.push(manifest.to_string());
    }
    manifests.sort();
    manifests.dedup();
    Ok(manifests)
}

fn rewrite_version(path: &str, next: &str) -> Result<bool> {
    let content = std::fs::read_to_string(path)?;
    let mut in_package = false;
    let updated: String = content
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if trimmed == "[package]" {
                in_package = true;
            } else if trimmed.starts_with('[') && trimmed != "[package]" {
                in_package = false;
            }
            if in_package && trimmed.starts_with("version =") && !trimmed.contains("workspace") {
                replace_semver(line, next)
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    if updated == content {
        return Ok(false);
    }
    std::fs::write(path, updated)?;
    Ok(true)
}

fn replace_semver(line: &str, next: &str) -> String {
    if let Some(start) = line.find('"')
        && let Some(end) = line[start + 1..].find('"')
    {
        let before = &line[..start];
        let after = &line[start + 1 + end + 1..];
        return format!("{before}\"{next}\"{after}");
    }
    line.to_string()
}

fn bump_version(version: &str, level: &str) -> Result<String> {
    let parts: Vec<u64> = version
        .split('.')
        .map(|p| p.parse::<u64>().map_err(|e| format!("bad version: {e}")))
        .collect::<std::result::Result<_, _>>()?;
    if parts.len() != 3 {
        return Err(format!("expected x.y.z, got {version}").into());
    }
    let (major, minor, patch) = (parts[0], parts[1], parts[2]);
    Ok(match level {
        "major" => format!("{}.0.0", major + 1),
        "minor" => format!("{major}.{}.0", minor + 1),
        "patch" => format!("{major}.{minor}.{}", patch + 1),
        _ => unreachable!(),
    })
}

#[cfg(test)]
#[path = "../tests/unit/tests.rs"]
mod tests;

fn cmd_templates_bump() -> Result {
    let mirui_root = project_root();
    let templates_root = std::path::Path::new(&mirui_root)
        .parent()
        .ok_or("no parent of project root")?
        .join("mirui-templates");

    if !templates_root.exists() {
        println!(
            "  ⚠ mirui-templates not found at {} — skipping",
            templates_root.display()
        );
        return Ok(());
    }
    ensure_clean_worktree(&templates_root)?;

    let templates_root_str = templates_root.to_string_lossy().to_string();
    let version = read_version(&mirui_root)?;
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() < 2 {
        return Err(format!("can't parse mirui version: {version}").into());
    }
    let minor = format!("{}.{}", parts[0], parts[1]);

    // The template Cargo.toml files reference mirui via the
    // `{{mirui-version}}` placeholder, which cargo-generate substitutes
    // at generation time. We must not rewrite those literals — bump
    // only the placeholder's default in each template's
    // cargo-generate.toml.
    let mut changed_files = Vec::new();
    for path in find_files_named(&templates_root_str, "cargo-generate.toml") {
        if patch_cargo_generate_default(&path, &minor)? {
            changed_files.push(path);
        }
    }

    if changed_files.is_empty() {
        println!("  ✓ mirui-templates already defaults to {minor}");
        return Ok(());
    }

    for f in &changed_files {
        println!("  → patched {f}");
    }

    let msg = format!("🔧(release): bump mirui-version default to {minor}");
    stage_changed_files(&templates_root, &changed_files)?;
    let status = Command::new("git")
        .args(["commit", "-m", &msg])
        .current_dir(&templates_root)
        .status()
        .map_err(|e| format!("git commit failed: {e}"))?;
    if !status.success() {
        return Err("git commit failed in mirui-templates".into());
    }

    println!("  ✓ committed in mirui-templates");
    println!("  ⚠ push manually:");
    println!("      cd {} && git push", templates_root.display());

    Ok(())
}

fn ensure_clean_worktree(root: &std::path::Path) -> Result {
    let output = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("git status failed in {}: {e}", root.display()))?;
    if !output.status.success() {
        return Err(format!(
            "git status failed in {}: {}",
            root.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    if !output.stdout.is_empty() {
        return Err(format!(
            "working tree not clean in {}; refusing templates bump",
            root.display()
        )
        .into());
    }
    Ok(())
}

fn stage_changed_files(root: &std::path::Path, files: &[String]) -> Result {
    let mut command = Command::new("git");
    command.arg("add").arg("--");
    for file in files {
        let relative = std::path::Path::new(file)
            .strip_prefix(root)
            .map_err(|_| format!("changed template {} is outside {}", file, root.display()))?;
        command.arg(relative);
    }
    let status = command
        .current_dir(root)
        .status()
        .map_err(|e| format!("git add failed in {}: {e}", root.display()))?;
    if !status.success() {
        return Err("git add failed in mirui-templates".into());
    }
    Ok(())
}

fn patch_cargo_generate_default(path: &str, new_minor: &str) -> Result<bool> {
    let content = std::fs::read_to_string(path)?;
    let mut in_mirui_block = false;
    let mut changed = false;
    let updated: Vec<String> = content
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if trimmed == "[placeholders.mirui-version]" {
                in_mirui_block = true;
            } else if trimmed.starts_with('[') {
                in_mirui_block = false;
            }
            if in_mirui_block
                && trimmed.starts_with("default")
                && let Some(replaced) = replace_first_quoted(line, new_minor)
            {
                if replaced != line {
                    changed = true;
                }
                return replaced;
            }
            line.to_string()
        })
        .collect();
    if !changed {
        return Ok(false);
    }
    std::fs::write(path, updated.join("\n") + "\n")?;
    Ok(true)
}

fn replace_first_quoted(line: &str, new: &str) -> Option<String> {
    let start = line.find('"')?;
    let end = line[start + 1..].find('"')?;
    Some(format!(
        "{}\"{new}\"{}",
        &line[..start],
        &line[start + 1 + end + 1..]
    ))
}

fn find_files_named(root: &str, name: &str) -> Vec<String> {
    let mut result = Vec::new();
    fn walk(dir: &std::path::Path, name: &str, result: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let dirname = path.file_name().unwrap_or_default().to_string_lossy();
                if dirname != "target" && dirname != "node_modules" && dirname != ".git" {
                    walk(&path, name, result);
                }
            } else if path.file_name().is_some_and(|f| f == name) {
                result.push(path.to_string_lossy().into_owned());
            }
        }
    }
    walk(std::path::Path::new(root), name, &mut result);
    result.sort();
    result
}
