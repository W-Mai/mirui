use std::path::Path;

use super::audit;

#[test]
fn source_and_schema_are_in_sync() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let findings = audit::classify(root).unwrap();
    assert!(findings.is_empty(), "{}", findings.join("\n"));

    for (file, expected) in audit::mirrors(root).unwrap() {
        let actual = std::fs::read(root.join("mirui-schema/src").join(file)).unwrap();
        assert!(
            actual == expected.as_bytes(),
            "{file} is stale. Run `cargo xtask schema sync`."
        );
    }
}
