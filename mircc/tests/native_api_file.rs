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
