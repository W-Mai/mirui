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
