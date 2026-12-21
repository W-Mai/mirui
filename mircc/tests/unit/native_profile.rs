use super::*;
use mirvm::format::ModuleBuilder;

fn module(name: &str, version: u32, fingerprint: u64, ids: &[u16]) -> Vec<u8> {
    let mut builder = ModuleBuilder::new();
    let dep = builder.add_native_dependency(name, version, fingerprint);
    for &id in ids {
        builder.add_native_import(dep, id, 0, 0);
    }
    builder.encode()
}

#[cfg(feature = "audio")]
#[test]
fn audio_imports_select_the_builtin_manifest() {
    let api = mirui::api::MiruiAudio::description();
    let mut imports = Imports::new();
    let bytes = module(api.namespace, api.version, api.fingerprint, &[0]);
    collect(&mut imports, bytes).unwrap();
    let output = render(imports, BTreeMap::new()).unwrap();
    assert!(output.contains(r#"::mirui::api::MiruiAudio => ("mirui_audio","#));
}

#[test]
fn validates_versions_fingerprints_and_ids_even_without_call_instructions() {
    for api in [Mirui::description(), Mirx::description()] {
        for (version, fingerprint, ids) in [
            (api.version + 1, api.fingerprint, &[][..]),
            (api.version, api.fingerprint ^ 1, &[][..]),
            (
                api.version,
                api.fingerprint,
                &[api.callable_count() as u16][..],
            ),
        ] {
            let bytes = module(api.namespace, version, fingerprint, ids);
            assert!(
                collect(&mut Imports::new(), bytes)
                    .unwrap_err()
                    .contains(api.namespace)
            );
        }
    }
    for bytes in [
        module("lang", 1, 0, &[]),
        module("lang", 0, 1, &[]),
        module("lang", 0, 0, &[lang::INTRINSICS.len() as u16]),
    ] {
        assert!(
            collect(&mut Imports::new(), bytes)
                .unwrap_err()
                .contains("lang")
        );
    }
}

#[test]
fn extension_mappings_keep_empty_dependencies_and_require_one_consistent_identity() {
    let mut imports = Imports::new();
    collect(&mut imports, module("led", 3, 42, &[])).unwrap();
    assert!(
        collect(&mut imports, module("led", 3, 41, &[0]))
            .unwrap_err()
            .contains("conflicting")
    );
    assert!(collect(&mut imports, module("led", 4, 42, &[])).is_err());
    let paths = BTreeMap::from([("led".to_string(), api_path("::device::Led").unwrap())]);
    let text = render(imports, paths).unwrap();
    assert!(text.contains(r#"::device::Led => ("led", 3, 0x000000000000002a, [])"#));
}

#[test]
fn generated_code_only_interpolates_explicit_manifest_paths() {
    for path in [
        "",
        "a::<u8>",
        "x::A; fn extra() {}",
        "crate::api!()",
        "x => y",
    ] {
        assert!(api_path(path).is_err(), "{path:?}");
    }
    assert_eq!(api_path("crate::api::Led").unwrap(), "crate::api::Led");
    let name = "x\") }\nfn other() {";
    let mut imports = Imports::new();
    collect(&mut imports, module(name, 1, 5, &[1])).unwrap();
    assert!(
        render(imports, BTreeMap::new())
            .unwrap_err()
            .contains("--api")
    );
    let mut imports = Imports::new();
    collect(&mut imports, module(name, 1, 5, &[1])).unwrap();
    let code = render(
        imports,
        BTreeMap::from([(name.to_string(), "crate::Test".to_string())]),
    )
    .unwrap();
    assert!(code.contains(&format!("{name:?}")));
    syn::parse_str::<syn::Expr>(&code).unwrap();
}
