//! A feature namespace mounted inside the framework crate is reached by its
//! native path: `mirui::demo::Knob` is the `Knob` of namespace `mirui_demo`.

use std::path::Path;

use mircc::new_pipeline::{self, Input};
use mirui_schema::api::*;

static DESC: ApiDescription = ApiDescription {
    namespace: "mirui_demo",
    mount: "mirui::demo",
    version: 1,
    types: &[TypeDesc {
        name: "Knob",
        generics: &[],
        kind: TypeKind::Enum {
            variants: &[
                VariantDesc {
                    name: "Low",
                    discriminant: 0,
                    shape: Shape::Unit,
                    fields: &[],
                },
                VariantDesc {
                    name: "High",
                    discriminant: 1,
                    shape: Shape::Unit,
                    fields: &[],
                },
            ],
        },
        derives: Derives::COPY,
    }],
    ..ApiDescription::EMPTY
}
.sealed();

fn check(text: &str) -> Result<(), String> {
    let apis = new_pipeline::catalog_apis(&[&DESC]);
    let input = Input::Text {
        path: Path::new("mounted.rs"),
        text,
    };
    new_pipeline::program(&input, &apis)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[test]
fn mounted_namespace_types_resolve_at_their_native_path() {
    let apis = new_pipeline::catalog_apis(&[&DESC]);
    let catalog = SliceCatalog(&apis);
    assert_eq!(catalog.mounted_at("mirui", "demo"), Some("mirui_demo"));
    assert_eq!(catalog.mounted_at("mirui", "anim"), None);

    check(
        "use mirui::demo::Knob;\n\
         fn probe() -> i32 { let k = mirui::demo::Knob::High; match k { Knob::Low => 0, Knob::High => 1 } }\n",
    )
    .unwrap();
    let missing = check("fn probe() -> i32 { let _k = mirui::anim::Knob::High; 0 }\n");
    assert!(
        missing.is_err_and(|e| e.contains("cannot find value")),
        "Knob is not under mirui::anim"
    );
}
