//! `mircc --extension <file>` loads a description file written from the
//! same `'static` description.

use mirui_schema::api::*;

static DESC: ApiDescription = ApiDescription {
    namespace: "demo_ext",
    mount: "",
    version: 3,
    types: &[TypeDesc {
        name: "Knob",
        generics: &[],
        kind: TypeKind::Struct {
            shape: Shape::Named,
            fields: &[FieldDesc {
                name: "turns",
                ty: TyRef::Option(&TyRef::I32),
            }],
        },
        derives: Derives::COPY,
    }],
    modules: &[ModuleDesc {
        path: "",
        consts: &[],
        fns: &[FnDesc {
            name: "spin",
            receiver: Receiver::None,
            params: &[ParamDesc {
                name: "knob",
                ty: TyRef::Named(TypePath::new("demo_ext", "Knob")),
            }],
            ret: TyRef::Tuple(&[TyRef::I64, TyRef::Bool]),
            caps: Caps::WRITE_WORLD,
            is_const: false,
            erased: &[],
        }],
    }],
    ..ApiDescription::EMPTY
}
.sealed();

#[test]
fn extension_file_loads_into_the_compiler_catalog() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let path = dir.join("demo_ext.mrapi");
    std::fs::write(&path, wire::encode(&DESC)).unwrap();
    let compiler = mircc::Compiler::new().with_api_file(&path).unwrap();
    let catalog = compiler.api_catalog();
    assert_eq!(catalog.description("demo_ext").copied(), Some(DESC));
    assert!(catalog.find_fn("demo_ext", "spin").is_some());

    std::fs::write(&path, b"MIRUIAPI").unwrap();
    assert!(mircc::Compiler::new().with_api_file(&path).is_err());

    let status = std::process::Command::new(env!("CARGO_BIN_EXE_mircc"))
        .args(["compile", "missing.rs", "--extension"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(!status.status.success());
    assert!(String::from_utf8_lossy(&status.stderr).contains("invalid API description"));
}

#[test]
fn inspect_description_shows_types_signatures_and_the_same_ids_as_a_profile() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let file = dir.join("standalone.mrapi");
    let bytes = wire::encode(&DESC);
    std::fs::write(&file, &bytes).unwrap();
    let inspect = |path: &std::path::Path| {
        std::process::Command::new(env!("CARGO_BIN_EXE_mircc"))
            .arg("inspect")
            .arg(path)
            .output()
            .unwrap()
    };
    let output = inspect(&file);
    assert!(output.status.success(), "{output:?}");
    let report = String::from_utf8(output.stdout).unwrap();
    assert!(report.contains(&format!("\"demo_ext\" v3  0x{:016x}", DESC.fingerprint)));
    assert!(report.contains(&format!("MIRUIAPI v{API_FORMAT_VERSION}")));
    assert!(report.contains("struct Knob { turns: Option<i32> }"));
    assert!(report.contains("demo_ext#0"));
    assert!(report.contains("spin(knob: Knob) -> (i64, bool)"));
    assert!(!report.contains("unresolved"));

    // Content identifies the format even without a filename extension.
    let other = dir.join("native-description");
    std::fs::write(&other, &bytes).unwrap();
    assert_eq!(inspect(&other).stdout, report.as_bytes());

    let extra = std::process::Command::new(env!("CARGO_BIN_EXE_mircc"))
        .arg("inspect")
        .arg(&file)
        .arg("--extension")
        .arg(&other)
        .output()
        .unwrap();
    assert!(!extra.status.success());
    assert!(extra.stdout.is_empty());
    assert!(
        String::from_utf8(extra.stderr)
            .unwrap()
            .contains("only supported for a native profile")
    );

    let empty = ApiDescription {
        namespace: "assets",
        mount: "demo::assets",
        ..ApiDescription::EMPTY
    }
    .sealed();
    std::fs::write(&file, wire::encode(&empty)).unwrap();
    let out = inspect(&file);
    assert!(out.status.success());
    let report = String::from_utf8(out.stdout).unwrap();
    assert!(report.contains("demo::assets"));
    assert!(report.contains("0 calls"));
    assert!(!report.contains("assets#"));
}

#[test]
fn inspect_generated_apis_lists_every_local_id_in_manifest_order() {
    use mirui::api::{Mirui, Mirx, NativeApi};

    for api in [Mirui::description(), Mirx::description()] {
        let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("{}.mrapi", api.namespace));
        std::fs::write(&file, wire::encode(api)).unwrap();
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_mircc"))
            .arg("inspect")
            .arg(file)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out.stderr);
        let report = String::from_utf8(out.stdout).unwrap();
        assert!(report.contains(&format!("0x{:016x}", api.fingerprint)));
        assert!(report.contains(&format!("{} calls", api.callable_count())));
        let prefix = format!("{}#", api.namespace);
        let ids = report.lines().filter_map(|line| {
            let row = line.trim_start().strip_prefix(&prefix)?;
            Some(
                row.split_whitespace()
                    .next()
                    .unwrap()
                    .parse::<u16>()
                    .unwrap(),
            )
        });
        assert!(ids.eq(api.callables().map(|(id, _)| id)));
    }
}

#[test]
fn inspect_rejects_invalid_description_without_a_partial_listing() {
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("invalid.mrapi");
    let mut corrupt = wire::encode(&DESC);
    let name = corrupt.windows(4).position(|s| s == b"spin").unwrap();
    corrupt[name] = b'X';
    for (bytes, reason) in [
        (&corrupt[..], "Fingerprint"),
        (&b"MIRUIAPI"[..], "Truncated"),
        (&b"MIRUIAPI\xff\xff"[..], "UnsupportedVersion"),
        (&b"not an API"[..], "BadMagic"),
    ] {
        std::fs::write(&file, bytes).unwrap();
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_mircc"))
            .arg("inspect")
            .arg(&file)
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(
            err.contains("invalid.mrapi") && err.contains("invalid API description"),
            "{err}"
        );
        assert!(err.contains(reason), "{err}");
    }
}

#[test]
fn inspect_profile_resolves_extension_ids_only_with_a_matching_description() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let path = dir.join("inspect-demo.mrapi");
    let device = dir.join("inspect-device.rs");
    std::fs::write(&path, wire::encode(&DESC)).unwrap();
    std::fs::write(
        &device,
        format!(
            "::mirvm::native_profile! {{ ::demo::Demo => (\"demo_ext\", 3, 0x{:016x}, [0]) }}",
            DESC.fingerprint
        ),
    )
    .unwrap();
    let inspect = || {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_mircc"));
        cmd.arg("inspect").arg(&device);
        cmd
    };
    let report = inspect().output().unwrap();
    assert!(report.status.success(), "{report:?}");
    let unresolved = String::from_utf8(report.stdout).unwrap();
    assert!(unresolved.contains("demo_ext#0"));
    assert!(unresolved.contains("unresolved"));
    assert!(unresolved.contains("--extension"));
    assert!(!unresolved.contains("spin"));

    let resolved = inspect().arg("--extension").arg(&path).output().unwrap();
    assert!(resolved.status.success(), "{resolved:?}");
    let names = String::from_utf8(resolved.stdout).unwrap();
    assert!(names.contains("demo_ext#0"));
    assert!(names.contains("spin(Knob)"));
    assert!(!names.contains("unresolved"));

    let stale = ApiDescription { version: 4, ..DESC }.sealed();
    std::fs::write(&path, wire::encode(&stale)).unwrap();
    let failed = inspect().arg("--extension").arg(&path).output().unwrap();
    assert!(!failed.status.success());
    assert!(failed.stdout.is_empty());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("incompatible demo_ext"));

    let other = dir.join("inspect-conflict.mrapi");
    std::fs::write(&other, wire::encode(&DESC)).unwrap();
    let conflict = inspect()
        .arg("--extension")
        .arg(&other)
        .arg("--extension")
        .arg(&path)
        .output()
        .unwrap();
    assert!(!conflict.status.success());
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("conflicting API descriptions"));
}
