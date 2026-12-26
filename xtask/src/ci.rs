use std::collections::BTreeSet;
use std::process::{Command, Output};
use std::time::Instant;

use serde_json::Value;

use super::Result;

struct Check {
    name: &'static str,
    run: fn() -> Result,
}

const CHECKS: &[Check] = &[
    Check {
        name: "schema-check",
        run: super::schema::check,
    },
    Check {
        name: "test-layout",
        run: super::test_layout::check,
    },
    Check {
        name: "format",
        run: super::cmd_format,
    },
    Check {
        name: "cha-policy",
        run: super::cmd_cha_policy,
    },
    Check {
        name: "cha-analysis",
        run: super::cmd_cha_analysis,
    },
    Check {
        name: "build",
        run: super::cmd_build,
    },
    Check {
        name: "size",
        run: super::cmd_size,
    },
    Check {
        name: "host-clippy",
        run: super::cmd_host_clippy,
    },
    Check {
        name: "examples",
        run: super::cmd_examples,
    },
    Check {
        name: "wasm-check",
        run: super::cmd_wasm_check,
    },
    Check {
        name: "riscv-check",
        run: super::cmd_riscv_clippy,
    },
    Check {
        name: "linux-fb-check",
        run: super::cmd_linux_fb_check,
    },
    Check {
        name: "tui-check",
        run: super::cmd_tui_check,
    },
    Check {
        name: "tests-std",
        run: || test_suite(false, false),
    },
    Check {
        name: "contracts-std",
        run: || test_suite(false, true),
    },
    Check {
        name: "tests-linux-fb",
        run: || test_suite(true, false),
    },
    Check {
        name: "contracts-linux-fb",
        run: || test_suite(true, true),
    },
];

fn select(args: &[String]) -> Result<Vec<&'static Check>> {
    if args.is_empty() {
        return Ok(CHECKS.iter().collect());
    }
    let mut names = BTreeSet::new();
    args.iter()
        .map(|name| {
            if !names.insert(name) {
                return Err(format!("duplicate CI check: {name}").into());
            }
            CHECKS
                .iter()
                .find(|check| check.name == name)
                .ok_or_else(|| {
                    format!("unknown CI check: {name}; use cargo xtask ci --list").into()
                })
        })
        .collect()
}

pub(super) fn run(args: &[String]) -> Result {
    if args == ["--list"] {
        for check in CHECKS {
            println!("{}", check.name);
        }
        return Ok(());
    }
    let checks = select(args)?;
    for check in checks {
        let grouped = std::env::var_os("GITHUB_ACTIONS").is_some();
        if grouped {
            println!("::group::{}", check.name);
        }
        println!("\n=== xtask: {} ===", check.name);
        let start = Instant::now();
        let result = (check.run)();
        println!(
            "=== {}: {} ({:.3}s wall) ===",
            check.name,
            if result.is_ok() { "passed" } else { "failed" },
            start.elapsed().as_secs_f64()
        );
        if grouped {
            println!("::endgroup::");
        }
        result?;
    }
    println!("\n✅ Selected CI checks passed.");
    if args.is_empty()
        && std::env::var_os("GITHUB_ACTIONS").is_none()
        && std::env::var_os("CI").is_none()
    {
        suggest_showcase_updates();
    }
    Ok(())
}

fn suggest_showcase_updates() {
    let script = format!("{}/docs/scripts/showcase.mjs", super::project_root());
    if !std::path::Path::new(&script).exists() {
        return;
    }
    if let Ok(output) = Command::new("node")
        .args([script.as_str(), "--suggest"])
        .output()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        if !stdout.trim().is_empty() {
            print!("{stdout}");
        }
    }
}

pub(super) fn timed_output(name: &str, command: &mut Command) -> std::io::Result<Output> {
    println!("  → {name}");
    let start = Instant::now();
    let result = command.output();
    println!("  ← {name} ({:.3}s wall)", start.elapsed().as_secs_f64());
    result
}

fn optional_prerequisite(reason: &str, required: bool) -> Result {
    if required {
        return Err(format!("required CI prerequisite unavailable: {reason}").into());
    }
    println!("  ⏭ {reason}");
    Ok(())
}

pub(super) fn skip_local(reason: &str) -> Result {
    optional_prerequisite(reason, std::env::var_os("GITHUB_ACTIONS").is_some())
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct FeaturedTest {
    package: String,
    name: String,
    required_features: Vec<String>,
}

#[derive(Debug, Default, PartialEq)]
struct TestTargets {
    runtime: BTreeSet<String>,
    featured_runtime: BTreeSet<FeaturedTest>,
    contracts: BTreeSet<String>,
}

fn default_enabled_features(package: &Value) -> BTreeSet<String> {
    let mut enabled = BTreeSet::from(["std".to_owned()]);
    if let Some(defaults) = package
        .pointer("/features/default")
        .and_then(Value::as_array)
    {
        for feature in defaults {
            if let Some(name) = feature.as_str() {
                enabled.insert(name.to_owned());
            }
        }
    }
    enabled
}

fn partition(metadata: &Value) -> Result<TestTargets> {
    let mut result = TestTargets::default();
    let mut all = BTreeSet::new();
    for package in metadata["packages"]
        .as_array()
        .ok_or("missing metadata packages")?
    {
        let package_name = package["name"]
            .as_str()
            .ok_or("missing package name")?
            .to_owned();
        let default_features = default_enabled_features(package);
        let target_entries: Vec<(String, Vec<String>)> = package["targets"]
            .as_array()
            .ok_or("missing package targets")?
            .iter()
            .filter(|target| {
                target["kind"]
                    .as_array()
                    .is_some_and(|kinds| kinds.iter().any(|kind| kind == "test"))
            })
            .filter_map(|target| {
                let name = target["name"].as_str()?.to_owned();
                let required_features = target
                    .get("required-features")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| item.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                Some((name, required_features))
            })
            .collect();
        let targets: BTreeSet<_> = target_entries
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        let contracts: BTreeSet<_> = match package.pointer("/metadata/ci/contract-tests") {
            None => BTreeSet::new(),
            Some(value) => value
                .as_array()
                .ok_or("contract-tests must be an array")?
                .iter()
                .map(|name| {
                    name.as_str()
                        .map(str::to_owned)
                        .ok_or("contract-tests entries must be strings")
                })
                .collect::<std::result::Result<_, _>>()?,
        };
        if let Some(name) = contracts.difference(&targets).next() {
            return Err(format!("unknown contract test {name} in {}", package["name"]).into());
        }
        for (name, required_features) in target_entries {
            if !all.insert(name.clone()) {
                return Err(format!("ambiguous workspace integration test name: {name}").into());
            }
            if contracts.contains(&name) {
                result.contracts.insert(name);
            } else if required_features
                .iter()
                .all(|feature| default_features.contains(feature))
            {
                result.runtime.insert(name);
            } else {
                result.featured_runtime.insert(FeaturedTest {
                    package: package_name.clone(),
                    name,
                    required_features,
                });
            }
        }
    }
    Ok(result)
}

fn test_suite(linux: bool, contracts: bool) -> Result {
    if linux && !cfg!(target_os = "linux") {
        return skip_local("Linux framebuffer tests require a Linux host");
    }
    let metadata = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(super::project_root())
        .output()?;
    if !metadata.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&metadata.stderr)
        )
        .into());
    }
    let targets = partition(&serde_json::from_slice(&metadata.stdout)?)?;
    let features = if linux { "std,linux-fb" } else { "std" };
    let base = ["test", "--workspace", "--features", features];
    if !contracts {
        let mut args = base.to_vec();
        args.extend(["--lib", "--bins"]);
        super::cargo(&args)?;
    }
    let selected = if contracts {
        &targets.contracts
    } else {
        &targets.runtime
    };
    if !selected.is_empty() {
        let mut args = base.to_vec();
        for name in selected {
            args.extend(["--test", name]);
        }
        super::cargo(&args)?;
    }
    if !contracts {
        for target in &targets.featured_runtime {
            let feature_list = target.required_features.join(",");
            super::cargo(&[
                "test",
                "-p",
                &target.package,
                "--features",
                &feature_list,
                "--test",
                &target.name,
            ])?;
        }
        if !linux {
            // Exercise non-default feature-gated tests that workspace default features skip.
            super::cargo(&[
                "test",
                "-p",
                "mirui",
                "--features",
                "std,preview-registry",
                "--test",
                "mirui_app_ecs",
                "preview",
            ])?;
            super::cargo(&[
                "test",
                "-p",
                "mirui",
                "--features",
                "std,sync",
                "--test",
                "mirui_render_text",
                "backend_target",
            ])?;
            super::cargo(&[
                "test",
                "-p",
                "mirui",
                "--features",
                "std,sdl-gpu",
                "--lib",
                "--no-run",
            ])?;
            super::cargo(&[
                "test",
                "-p",
                "mirui",
                "--features",
                "std,wgpu",
                "--lib",
                "--no-run",
            ])?;
        }
        let mut args = base.to_vec();
        args.push("--doc");
        super::cargo(&args)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/ci.rs"]
mod tests;
