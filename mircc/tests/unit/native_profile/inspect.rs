use super::*;
use mirui::api::{Mirui, NativeApi};

#[test]
fn accepts_empty_profiles_and_namespaces_with_no_calls() {
    assert_eq!(
        inspect(b"::mirvm::native_profile! {}", &[]).unwrap(),
        "Native profile  0 calls\n"
    );
    let api = Mirui::description();
    let source = format!(
        "mirvm::native_profile! {{\n // Assets only\n Mirui => (\"mirui\", {}, 0x{:016x}, []),\n}}",
        api.version, api.fingerprint
    );
    let output = inspect(source.as_bytes(), &[]).unwrap();
    assert!(output.contains(&format!("0/{} calls", api.callable_count())));
    assert!(!output.contains("mirui#"));
}

#[test]
fn rejects_stale_manifests_and_out_of_range_ids() {
    let api = Mirui::description();
    for (version, fingerprint, id, expected) in [
        (api.version + 1, api.fingerprint, 0, "version"),
        (api.version, api.fingerprint ^ 1, 0, "fingerprint"),
        (api.version, api.fingerprint, api.callable_count(), "mirui#"),
    ] {
        let expr =
            format!("native_profile! {{ Mirui => (\"mirui\", {version}, {fingerprint}, [{id}]) }}");
        let message = inspect(expr.as_bytes(), &[]).unwrap_err();
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn accepts_only_literal_profiles_with_well_ordered_ids() {
    for invalid in [
        "include!(\"other.rs\")",
        "native_profile! {} fn extra() {}",
        "native_profile! { Api => (\"foo\", 1, 0, [a()]) }",
        "native_profile! { Api => (\"foo\", 1, 0, [1, 1]) }",
        "native_profile! { Api => (\"foo\", 1, 0, [2, 1]) }",
        "native_profile! { Api => (\"foo\", 1, 0, [65536]) }",
        "native_profile! { Api => (\"foo\", 1, 0, [1u32]) }",
        "native_profile! { Api => (\"foo\", 1, 0, [], 3) }",
        "native_profile! { Api => (\"lang\", 0, 0, []) }",
        "native_profile! { A => (\"foo\", 1, 2, []), B => (\"foo\", 1, 2, []) }",
    ] {
        assert!(
            inspect(invalid.as_bytes(), &[])
                .unwrap_err()
                .contains("invalid native profile"),
            "{invalid}"
        );
    }
}
