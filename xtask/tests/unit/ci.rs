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
    assert!(partition(&json!({"packages": [package(&["a"], &[]), package(&["a"], &[])]})).is_err());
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
        serde_json::from_str(include_str!("../../../.github/ci-matrix.json")).unwrap();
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
                "host-clippy" | "riscv-check" | "tui-check" => {
                    assert!(components.contains("clippy"))
                }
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
    let workflow = include_str!("../../../.github/workflows/ci.yml");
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
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/scripts/ci-summary.sh");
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
