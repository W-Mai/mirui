//! Widget names follow the scope that declared the import.
use mircc::Compiler;
use mirui::api::NativeApi;
use mirvm::{Module, ModulePackage};
macro_rules! panel {
    ($module:ident, $ns:literal, $($extra:tt)*) => {
        mod $module {
            #[mirui::native(namespace = $ns, opaque, widget)]
            #[mirui::component]
            #[derive(Clone, Default)]
            pub struct Meter {
                #[property] pub level: i32,
                $($extra)*
            }
            mirui::native_manifest! {
                pub Api;
                namespace = $ns;
                version = 1;
                types: [Meter];
                widgets: [Meter];
            }
        }
    };
}
panel!(first, "first",);
panel!(second,"second", #[property] pub extra: i32,);

fn compile(compiler: &Compiler, imports: &str, node: &str) -> Result<Vec<String>, String> {
    let code = format!(
        "use mirui::prelude::*; {imports}\n#[compose(export)] pub fn panel() {{ ui! {{ {node} }} }}"
    );
    let out = compiler.compile_str(&code).map_err(|e| e.to_string())?;
    let m = Module::from_mirx(ModulePackage::new(out.mrvm_bytes).encode_mirx().unwrap()).unwrap();
    let v = m.view().unwrap();
    let mut used = Vec::new();
    for i in 0..v.native_import_count() {
        let r = v.get_native_import(i).unwrap();
        let d = v.get_native_dep(r.dependency).unwrap();
        let ns = v.get_str(d.namespace_str_idx).unwrap();
        if matches!(ns, "first" | "second") {
            used.push(ns.to_owned());
        }
    }
    Ok(used)
}
#[test]
fn names_select_one_owner_for_construction_and_all_fields() {
    for [one, two] in [
        [first::Api::description(), second::Api::description()],
        [second::Api::description(), first::Api::description()],
    ] {
        let c = Compiler::new().with_api(one).with_api(two);
        for (imports, name) in [
            ("use second::Meter;", "Meter"),
            ("use second::Meter as Dial;", "Dial"),
            ("use first::*; use second::Meter;", "Meter"),
        ] {
            let used = compile(&c, imports, &format!("{name}(level:1,extra:2)")).unwrap();
            assert!(
                used.len() >= 3 && used.iter().all(|s| s == "second"),
                "{used:?}"
            );
        }
        let e = compile(&c, "use first::Meter;", "Meter(extra:1)").unwrap_err();
        assert!(
            e.contains("first::Meter") && e.contains("extra") && e.contains("2:"),
            "{e}"
        );
        let e = compile(&c, "use first::*; use second::*;", "Meter()").unwrap_err();
        assert!(
            e.contains("first::Meter") && e.contains("second::Meter") && e.contains("2:"),
            "{e}"
        );
        let e = compile(&c, "", "Meter()").unwrap_err();
        assert!(e.contains("Meter") && e.contains("2:"), "{e}");
        let used = compile(
            &c,
            "#[component] #[derive(Default,Clone)] pub struct Meter { #[property] pub level: i32 }",
            "Meter(level:1)",
        )
        .unwrap();
        assert!(used.is_empty(), "{used:?}");
    }
}
#[test]
fn missing_external_definition_cannot_select_another_extension() {
    let c = Compiler::new().with_api(first::Api::description());
    let e = compile(&c, "use second::Meter;", "Meter()").unwrap_err();
    assert!(e.contains("second::Meter"), "{e}");
}

#[test]
fn a_target_cannot_be_written_twice_in_one_layer() {
    for node in [
        r#"Text("a",text:"b")"#,
        r#"Button(text:"b","a")"#,
        "View(width: 1, frame: 3)",
        "View(gap: 9, column_gap: 2)",
        "View(bg_color: Color::rgb(0,0,0),bg_color: Color::rgb(255,255,255))",
        "Slider(value:1,value:$ 2)",
    ] {
        let e = compile(&Compiler::new(), "", node).unwrap_err();
        assert!(e.contains("duplicate") && e.contains("2:"), "{node}: {e}");
    }
}

#[test]
fn a_constructor_requires_its_inputs_and_owns_its_primary_data() {
    for (decl, node, reason) in [
        ("", "MirrorOf()", "source"),
        (
            "#[component] pub struct Chip { #[property] pub level:i32 }",
            "Chip(level:8)[Chip { level:7 }]",
            "primary",
        ),
        ("", "Slider()[Slider::default()]", "primary"),
    ] {
        let e = compile(&Compiler::new(), decl, node).unwrap_err();
        assert!(e.contains(reason) && e.contains("2:"), "{node}: {e}");
    }
}

#[test]
fn data_visibility_alone_does_not_grant_a_widget_input() {
    let local = "#[component] #[derive(Default)] pub struct Data { pub state:i32 }";
    let c = Compiler::new();
    compile(&c, local, "View()[Data { state: 2 }]").unwrap();
    for node in ["Data(state:2)", "Data(state:$ 2)"] {
        let err = compile(&c, local, node).unwrap_err();
        assert!(
            err.contains("declared input `state`") && err.contains("2:"),
            "{err}"
        );
    }
    let err = compile(
        &c,
        "#[component] #[derive(Default)] pub struct Data { #[property] pub width:i32 }",
        "Data()",
    )
    .unwrap_err();
    assert!(
        err.contains("common style field `width`") && err.contains("1:"),
        "{err}"
    );
}
