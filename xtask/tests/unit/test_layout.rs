use mirui_test_support::temp::TempDir;

use super::check_workspace;

fn clean_workspace() -> TempDir {
    let dir = TempDir::new("xtask-test-layout");
    dir.write(
        "Cargo.toml",
        r#"
[workspace]
members = ["member"]

[package]
name = "root"
version = "0.1.0"
"#,
    );
    dir.write("src/lib.rs", "pub fn ok() -> u32 { 1 }\n");
    dir.write(
        "member/Cargo.toml",
        r#"
[package]
name = "member"
version = "0.1.0"

[package.metadata.ci]
contract-tests = ["member_contracts"]

[[test]]
name = "member_feat"
path = "tests/member_feat/main.rs"
required-features = ["extra"]
"#,
    );
    dir.write(
        "member/src/lib.rs",
        r#"
pub fn hi() -> u32 { 2 }

#[cfg(test)]
#[path = "../tests/unit/lib_tests.rs"]
mod tests;
"#,
    );
    dir.write(
        "member/tests/unit/lib_tests.rs",
        "#[test]\nfn works() { assert_eq!(super::hi(), 2); }\n",
    );
    dir.write(
        "member/tests/member_contracts/main.rs",
        "#[test]\nfn ui() { let t = trybuild::TestCases::new(); t.pass(\"ui/*.rs\"); }\n",
    );
    dir.write(
        "member/tests/member_feat/main.rs",
        "#![cfg(feature = \"extra\")]\n#[test]\nfn gated() {}\n",
    );
    dir
}

#[test]
fn clean_workspace_passes_all_rules() {
    let dir = clean_workspace();
    let summary = check_workspace(dir.path()).expect("clean fixture should pass");
    assert_eq!(summary.crates_checked, 2);
    assert_eq!(summary.src_files_checked, 2);
    assert_eq!(summary.test_files_checked, 3);
}

#[test]
fn r1_rejects_test_files_under_src() {
    let dir = clean_workspace();
    dir.write("src/foo_tests.rs", "#[test]\nfn bad() {}\n");
    dir.write("member/src/tests/nested.rs", "fn helper() {}\n");
    let errs = check_workspace(dir.path()).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.contains("[R1]") && e.contains("src/foo_tests.rs"))
    );
    assert!(
        errs.iter()
            .any(|e| e.contains("[R1]") && e.contains("member/src/tests/nested.rs"))
    );
}

#[test]
fn r2_rejects_inline_cfg_test_mod_and_standalone_tests_in_src() {
    let dir = clean_workspace();
    dir.write(
        "src/inline_mod.rs",
        "#[cfg(test)]\nmod tests {\n    #[test]\n    fn nope() {}\n}\n",
    );
    dir.write("src/standalone.rs", "#[test]\nfn stray() {}\n");
    // `#[cfg(any(test, feature = "std"))]` is allowed (production + test shared utility).
    dir.write(
        "src/shared_util.rs",
        "#[cfg(any(test, feature = \"std\"))]\npub mod mock { pub fn now() -> u64 { 0 } }\n",
    );
    let errs = check_workspace(dir.path()).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.contains("[R2]") && e.contains("src/inline_mod.rs"))
    );
    assert!(
        errs.iter()
            .any(|e| e.contains("[R2]") && e.contains("src/standalone.rs"))
    );
    assert!(!errs.iter().any(|e| e.contains("src/shared_util.rs")));
}

#[test]
fn r2_rejects_inline_proof_mods_in_src_but_allows_externalized_path_hooks() {
    let dir = clean_workspace();
    dir.write(
        "src/inline_kani.rs",
        "#[cfg(kani)]\nmod kani_proofs {\n    #[kani::proof]\n    fn bad() {}\n}\n",
    );
    dir.write(
        "src/inline_verus.rs",
        "#[cfg(verus_keep_ghost)]\nmod verus_proofs {\n    fn bad() {}\n}\n",
    );
    dir.write(
        "src/standalone_kani.rs",
        "#[kani::proof]\nfn stray_proof() {}\n",
    );
    dir.write(
        "src/external_proofs.rs",
        "#[cfg(kani)]\n#[path = \"../proofs/kani/ok.rs\"]\nmod kani_proofs;\n\n#[cfg(verus_keep_ghost)]\n#[path = \"../proofs/verus/ok.rs\"]\nmod verus_proofs;\n",
    );
    let errs = check_workspace(dir.path()).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.contains("[R2]") && e.contains("src/inline_kani.rs"))
    );
    assert!(
        errs.iter()
            .any(|e| e.contains("[R2]") && e.contains("src/inline_verus.rs"))
    );
    assert!(
        errs.iter()
            .any(|e| e.contains("[R2]") && e.contains("src/standalone_kani.rs"))
    );
    assert!(!errs.iter().any(|e| e.contains("src/external_proofs.rs")));
}

#[test]
fn r3_rejects_loose_integration_test_binaries() {
    let dir = clean_workspace();
    dir.write("member/tests/stray_feature.rs", "#[test]\nfn stray() {}\n");
    let errs = check_workspace(dir.path()).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.contains("[R3]") && e.contains("stray_feature.rs"))
    );
}

#[test]
fn r4_rejects_multiple_trybuild_instances_or_missing_metadata() {
    let dir = clean_workspace();
    dir.write(
        "member/tests/member_extra/main.rs",
        "#[test]\nfn second() { let _ = trybuild::TestCases::new(); }\n",
    );
    dir.write(
        "tests/root_contracts/main.rs",
        "#[test]\nfn unregistered() { let _ = trybuild::TestCases::new(); }\n",
    );
    let errs = check_workspace(dir.path()).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.contains("[R4]") && e.contains("member") && e.contains("2"))
    );
    assert!(
        errs.iter()
            .any(|e| e.contains("[R4]") && e.contains("contract-tests"))
    );
}

#[test]
fn r5_rejects_src_piercing_in_integration_tests_outside_unit() {
    let dir = clean_workspace();
    dir.write(
        "member/tests/member_suite/main.rs",
        "#[path = \"../../src/lib.rs\"]\nmod private;\n",
    );
    let errs = check_workspace(dir.path()).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.contains("[R5]") && e.contains("member_suite/main.rs"))
    );
}

#[test]
fn r6_rejects_duplicate_global_alloc() {
    let dir = clean_workspace();
    dir.write(
        "member/tests/member_alloc/main.rs",
        "struct A;\nunsafe impl GlobalAlloc for A {}\n",
    );
    let errs = check_workspace(dir.path()).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.contains("[R6]") && e.contains("member_alloc/main.rs"))
    );
}

#[test]
fn r7_rejects_inner_feature_cfg_without_required_features() {
    let dir = clean_workspace();
    dir.write(
        "member/tests/member_missing_req/main.rs",
        "#![cfg(feature = \"secret\")]\n#[test]\nfn silent_skip() {}\n",
    );
    let errs = check_workspace(dir.path()).unwrap_err();
    assert!(
        errs.iter().any(|e| e.contains("[R7]")
            && e.contains("member_missing_req")
            && e.contains("secret"))
    );
}

#[test]
fn real_repository_passes_test_layout() {
    let root = std::path::PathBuf::from(crate::project_root());
    check_workspace(&root).unwrap_or_else(|errs| {
        panic!("repository violated test-layout:\n{}", errs.join("\n"));
    });
}
