use super::*;
use mirui::api::{Mirui, NativeApi};
use mirvm::ModulePackage;

#[test]
fn drawing_snapshots_are_per_reader_and_accumulate_partial_frames() {
    let mut drawing = Drawing::new();
    let initial = drawing.snapshot_since(0).unwrap();
    assert_eq!(initial, r#"{"revision":1,"features":[]}"#);
    assert!(drawing.snapshot_since(1).is_none());
    drawing.observe(RenderFeature::AffineGeometry);
    drawing.observe(RenderFeature::AffineGeometry);
    let flat = drawing.snapshot_since(1).unwrap();
    assert_eq!(flat, r#"{"revision":2,"features":["AffineGeometry"]}"#);
    assert_eq!(drawing.snapshot_since(0).as_ref(), Some(&flat));
    assert!(drawing.snapshot_since(2).is_none());
    drawing.observe(RenderFeature::ProjectiveGeometry);
    drawing.observe(RenderFeature::AffineGeometry);
    assert_eq!(
        drawing.snapshot_since(2).unwrap(),
        r#"{"revision":3,"features":["AffineGeometry","ProjectiveGeometry"]}"#
    );
    drawing.reset();
    assert_eq!(
        drawing.snapshot_since(3).unwrap(),
        r#"{"revision":4,"features":[]}"#
    );
}

#[test]
fn only_final_bytes_and_installed_calls_determine_compatibility() {
    let compiled = crate::playground_compiler()
        .compile_str(
            r#"
        use mirui::prelude::*;
        #[compose(export)]
        pub fn panel() -> Entity { ui! { Text("title") } }
    "#,
        )
        .unwrap();
    let bytes = ModulePackage::new(compiled.mrvm_bytes)
        .encode_mirx()
        .unwrap();
    let limit = bytes.len() as u32;
    let mut manifest =
        include_str!("../../../../../extensions/live/tests/fixtures/native-manifest.hex")
            .trim()
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect::<Vec<_>>();
    let check = |manifest: &[u8]| check_device_json(bytes.clone(), manifest, limit);
    assert!(check_device_json(bytes.clone(), &[], limit - 1).contains("\"too_large\""));
    assert!(check_device_json(vec![0], &manifest, limit).contains("\"invalid_module\""));
    assert!(check(&[]).contains("\"invalid_manifest\""));
    manifest[42..50].copy_from_slice(&Mirui::BINDING.description.fingerprint.to_le_bytes());
    let blocked = check(&manifest);
    assert!(blocked.contains("\"blocked\""), "{blocked}");
    assert!(blocked.contains("\"kind\":\"call\""));
    manifest.truncate(59);
    manifest[50..59].fill(0);
    manifest[51..55].copy_from_slice(&65536u32.to_le_bytes());
    let ready = check(&manifest);
    assert!(ready.contains("\"ready\""), "{ready}");
    for (code, value) in [(0, "null"), (1, "false"), (2, "true")] {
        manifest[1] = code;
        let result = check(&manifest);
        assert!(result.contains("\"ready\""), "{result}");
        assert!(result.contains(&format!(r#""ProjectiveGeometry":{value}"#)));
    }
    manifest[49] ^= 1;
    assert!(check(&manifest).contains("\"kind\":\"fingerprint\""));
    manifest[38] ^= 1;
    assert!(check(&manifest).contains("\"kind\":\"version\""));
    manifest[33] = b'?';
    assert!(check(&manifest).contains("\"kind\":\"namespace\""));
}
