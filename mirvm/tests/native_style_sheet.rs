#![cfg(feature = "std")]
//! A `StyleSheet` built by native calls, installed by an installer with
//! `SetupInstallStyleSheet` aux 1: its classes are tracked per module like
//! those of a sheet built with `SetupAddStyleClass`, so a reload replaces
//! them and an unload removes them.

use mirui::api::NativeApi;
use mirui::app::App;
use mirui::ecs::World;
use mirui::ui::StyleSheet;
use mirvm::format::{FunctionFlags, FunctionSlots, Inst, ModuleBuilder, Op, SystemDesc};
use mirvm::{MirvmAppExt, Module, VmError, VmRuntime};

mod ext {
    use mirui::prelude::*;
    use mirui::ui::StyleSheet;

    /// A sheet with one class, `name`, built as native code builds one.
    #[mirui::native(namespace = "sheets", path = "")]
    pub fn sheet(accent: bool) -> StyleSheet {
        let name = if accent { "accent" } else { "card" };
        StyleSheet::new().class(name, style!(border_radius: 4))
    }

    mirui::native_manifest! {
        pub Sheets;
        namespace = "sheets";
        version = 1;
        fns: [sheet];
    }
}

/// A module whose exported installer installs `sheet(accent)` (aux 1), or
/// pushes a non-handle value when `bad`.
fn module(accent: bool, bad: bool) -> Module {
    let mut b = ModuleBuilder::new();
    let dep = b.add_native_dependency("sheets", 1, ext::Sheets::description().fingerprint);
    let sheet = b.add_native_import(dep, 0, 1, 1);
    let mut code = if bad {
        vec![Inst::new(Op::PushSmallI32, 0, 1)]
    } else {
        vec![
            Inst::op(if accent { Op::PushTrue } else { Op::PushFalse }),
            Inst::new(Op::NativeCall, 0, sheet),
        ]
    };
    code.push(Inst::new(Op::SetupInstallStyleSheet, 1, 0));
    code.push(Inst::op(Op::Ret));
    let fn_idx = b.add_function_slots(
        "setup",
        FunctionFlags::SCOPED_STRINGS,
        FunctionSlots {
            param_slots: 0,
            ret_slots: 0,
            local_slots: 0,
            max_stack: 2,
        },
        code,
    );
    b.add_system(
        "setup",
        SystemDesc {
            fn_idx,
            install: true,
            exported: true,
            ..SystemDesc::default()
        },
        0,
    );
    Module::from_mrvm(b.encode()).expect("verify module")
}

fn classes(world: &World) -> Vec<String> {
    world
        .resource::<StyleSheet>()
        .map(|sheet| sheet.class_names().map(String::from).collect())
        .unwrap_or_default()
}

#[test]
fn a_native_sheet_installs_reloads_and_unloads_with_its_module() {
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ext::Sheets>().unwrap());
    let hud = app.load_module(&module(true, false)).unwrap();
    app.install_module(&hud).unwrap();
    assert_eq!(classes(&app.world), ["accent"]);
    let handles = |world: &World| {
        world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0
    };
    // The sheet left its handle, and the handle went with the installer's frame.
    let live = handles(&app.world);
    app.install_module(&hud).unwrap();
    assert_eq!(classes(&app.world), ["accent"]);
    assert_eq!(handles(&app.world), live);

    // The new installer's classes replace the old ones.
    app.reload_module(&hud, &module(false, false)).unwrap();
    app.install_module(&hud).unwrap();
    assert_eq!(classes(&app.world), ["card"]);

    assert!(app.unload_module(&hud));
    assert!(classes(&app.world).is_empty());
}

#[test]
fn installing_a_value_that_is_no_native_sheet_fails() {
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ext::Sheets>().unwrap());
    let hud = app.load_module(&module(true, true)).unwrap();
    assert!(matches!(
        app.install_module(&hud),
        Err(VmError::TypeMismatch)
    ));
    assert!(classes(&app.world).is_empty());
}

#[test]
fn style_sheet_is_described_with_its_builders() {
    let desc = mirui::api::Mirui::description();
    for ty in ["StyleSheet", "ClassRule"] {
        assert!(desc.find_type(ty).is_some(), "{ty}");
    }
    let methods: Vec<&str> = desc
        .impls
        .iter()
        .filter(|i| matches!(&i.self_ty, mirui::api::TyRef::Named(p) if p.name == "StyleSheet"))
        .flat_map(|i| i.fns.iter().map(|f| f.name))
        .collect();
    for name in ["new", "class", "set", "remove", "default"] {
        assert!(methods.contains(&name), "{name}: {methods:?}");
    }
    let froms = desc
        .impls
        .iter()
        .filter(|i| {
            i.trait_name == Some("From")
                && matches!(&i.self_ty, mirui::api::TyRef::Named(p) if p.name == "ClassRule")
        })
        .count();
    assert_eq!(froms, 3);
}
