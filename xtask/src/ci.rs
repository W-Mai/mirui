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
        let mut args = base.to_vec();
        args.push("--doc");
        super::cargo(&args)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn check_selection_is_explicit_complete_and_rejects_typos_before_execution() {
        let all = select(&[]).unwrap();
        assert_eq!(all.len(), CHECKS.len());
        assert_eq!(
            all.iter().map(|c| c.name).collect::<BTreeSet<_>>().len(),
            all.len()
        );
        assert!(select(&["format".into(), "unknown".into()]).is_err());
        assert!(select(&["format".into(), "format".into()]).is_err());
        assert_eq!(
            select(&["size".into(), "build".into()])
                .unwrap()
                .iter()
                .map(|c| c.name)
                .collect::<Vec<_>>(),
            ["size", "build"]
        );
    }

    fn package(names: &[&str], contracts: &[&str]) -> Value {
        json!({"name": "fixture", "metadata": {"ci": {"contract-tests": contracts}},
            "targets": names.iter().map(|name| json!({"name": name, "kind": ["test"]})).collect::<Vec<_>>()})
    }

    #[test]
    fn new_tests_are_covered_once_without_maintaining_a_runtime_allowlist() {
        let metadata =
            json!({"packages": [package(&["runtime", "diagnostic", "new"], &["diagnostic"])]});
        let tests = partition(&metadata).unwrap();
        assert_eq!(tests.runtime, ["new".into(), "runtime".into()].into());
        assert_eq!(tests.contracts, ["diagnostic".into()].into());
        assert!(tests.runtime.is_disjoint(&tests.contracts));
    }

    #[test]
    fn stale_or_ambiguous_test_declarations_fail_closed() {
        assert!(partition(&json!({"packages": [package(&["a"], &["missing"])]})).is_err());
        assert!(
            partition(&json!({"packages": [package(&["a"], &[]), package(&["a"], &[])]})).is_err()
        );
    }

    #[test]
    fn required_features_partition_separates_non_default_targets() {
        let metadata = json!({
            "packages": [{
                "name": "fixture",
                "features": {"default": ["widget"], "widget": [], "host": []},
                "targets": [
                    {"name": "plain", "kind": ["test"]},
                    {"name": "default_feat", "kind": ["test"], "required-features": ["widget"]},
                    {"name": "std_feat", "kind": ["test"], "required-features": ["std"]},
                    {"name": "opt_feat", "kind": ["test"], "required-features": ["host"]},
                ]
            }]
        });
        let tests = partition(&metadata).unwrap();
        assert_eq!(
            tests.runtime,
            ["default_feat".into(), "plain".into(), "std_feat".into()].into()
        );
        assert_eq!(
            tests.featured_runtime,
            [FeaturedTest {
                package: "fixture".into(),
                name: "opt_feat".into(),
                required_features: vec!["host".into()],
            }]
            .into()
        );
    }

    #[test]
    fn repository_test_metadata_covers_every_integration_target() {
        let output = Command::new("cargo")
            .args(["metadata", "--no-deps", "--format-version", "1"])
            .current_dir(super::super::project_root())
            .output()
            .unwrap();
        assert!(output.status.success());
        let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
        let tests = partition(&metadata).unwrap();
        let count = metadata["packages"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|p| p["targets"].as_array().unwrap())
            .filter(|t| {
                t["kind"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|kind| kind == "test")
            })
            .count();
        assert_eq!(
            tests.runtime.len() + tests.featured_runtime.len() + tests.contracts.len(),
            count
        );
        assert!(!tests.contracts.is_empty());
    }

    #[test]
    fn workflow_groups_cover_every_registered_check_once() {
        let matrix: Value =
            serde_json::from_str(include_str!("../../.github/ci-matrix.json")).unwrap();
        let mut seen = BTreeSet::new();
        let mut groups = BTreeSet::new();
        for group in matrix["include"].as_array().unwrap() {
            assert!(groups.insert(group["name"].as_str().unwrap()));
            let names: Vec<_> = group["checks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|name| name.as_str().unwrap().to_owned())
                .collect();
            assert!(!names.is_empty());
            for check in select(&names).unwrap() {
                assert!(seen.insert(check.name), "repeated check {}", check.name);
            }
            assert!(group["native"].is_boolean());
            assert!(["", "format", "cha"].contains(&group["tool"].as_str().unwrap()));
            let components: BTreeSet<_> = group["components"]
                .as_str()
                .unwrap()
                .split(',')
                .filter(|component| !component.is_empty())
                .collect();
            for name in &names {
                match name.as_str() {
                    "format" => {
                        assert!(components.contains("rustfmt"));
                        assert_eq!(group["tool"], "format");
                    }
                    "host-clippy" | "riscv-check" => assert!(components.contains("clippy")),
                    "cha-policy" | "cha-analysis" => assert_eq!(group["tool"], "cha"),
                    _ => {}
                }
                if matches!(
                    name.as_str(),
                    "build"
                        | "size"
                        | "host-clippy"
                        | "examples"
                        | "linux-fb-check"
                        | "tests-std"
                        | "contracts-std"
                        | "tests-linux-fb"
                        | "contracts-linux-fb"
                ) {
                    assert_eq!(group["native"], true, "native libraries required by {name}");
                }
            }
            assert!(group["targets"].is_string());
            for (check, target) in [
                ("wasm-check", "wasm32-unknown-unknown"),
                ("riscv-check", "riscv32imc-unknown-none-elf"),
            ] {
                if names.iter().any(|name| name == check) {
                    assert!(
                        group["targets"]
                            .as_str()
                            .unwrap()
                            .split(',')
                            .any(|value| value == target)
                    );
                }
            }
        }
        assert_eq!(seen, CHECKS.iter().map(|check| check.name).collect());
    }

    #[test]
    fn workflow_forwards_matrix_prerequisites_to_the_toolchain_installer() {
        let workflow = include_str!("../../.github/workflows/ci.yml");
        let installer = workflow
            .split("dtolnay/rust-toolchain@")
            .nth(1)
            .unwrap()
            .split("- uses:")
            .next()
            .unwrap();
        for binding in [
            "components: ${{ matrix.components }}",
            "targets: ${{ matrix.targets }}",
        ] {
            assert!(
                installer.lines().any(|line| line.trim() == binding),
                "missing installer binding: {binding}"
            );
        }
    }

    #[test]
    fn missing_prerequisites_can_only_be_skipped_outside_ci() {
        assert!(optional_prerequisite("fixture target", false).is_ok());
        assert!(optional_prerequisite("fixture target", true).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn workflow_summary_rejects_failures_cancellation_skips_and_missing_results() {
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../.github/scripts/ci-summary.sh");
        for plan in ["success", "failure", "cancelled", "skipped", ""] {
            for checks in ["success", "failure", "cancelled", "skipped", ""] {
                let result = Command::new("bash")
                    .arg(&script)
                    .env("CI_PLAN_RESULT", plan)
                    .env("CI_CHECKS_RESULT", checks)
                    .output()
                    .unwrap();
                assert_eq!(
                    result.status.success(),
                    plan == "success" && checks == "success",
                    "plan={plan}, checks={checks}"
                );
            }
        }
    }
}
