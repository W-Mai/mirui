use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::World;
use mirui::types::{Color, Dimension, Fixed};
use mirui::ui::widgets::Button;
use mirui::ui::{Style, StyleSheet};
use mirvm::{MirvmAppExt, Module, VmRuntime};

#[path = "fixtures/install_style_sheet.rs"]
mod native;

/// The fixture compiled by the role lowering and by the typed pipeline.
fn compiled() -> [Module; 2] {
    let source = include_str!("fixtures/install_style_sheet.rs");
    [Compiler::new(), Compiler::new().with_new_pipeline()]
        .map(|c| Module::from_mrvm(c.compile_str(source).unwrap().mrvm_bytes).unwrap())
}

fn style<'a>(world: &'a World, name: &str) -> &'a Style {
    world.get::<Style>(world.find_by_id(name).unwrap()).unwrap()
}

fn button(world: &World) -> &Button {
    world
        .get::<Button>(world.find_by_id("pill").unwrap())
        .unwrap()
}

#[test]
fn chained_and_mutable_style_sheets_render_like_native() {
    for module in compiled() {
        chained_and_mutable_style_sheets_render_like_native_with(&module);
    }
}

fn chained_and_mutable_style_sheets_render_like_native_with(module: &Module) {
    for (export, install) in [
        ("setup", native::setup as fn(&mut mirui::app::Setup<'_>)),
        ("set_rules", native::set_rules),
    ] {
        let mut aot = App::headless(64, 24);
        aot.with_default_systems();
        let root = aot.spawn_root().id();
        aot.compose(root, native::panel());
        aot.install(install);

        let mut vm = App::headless(64, 24);
        vm.with_default_systems();
        let root = vm.spawn_root().id();
        let id = vm.load_module(module).unwrap().id();
        VmRuntime::mount(&mut vm.world, root, id, "panel", &[]).unwrap();
        vm.install_module((id, export)).unwrap();

        aot.step();
        vm.step();

        let aot_button = button(&aot.world);
        let vm_button = button(&vm.world);
        assert_eq!(vm_button.normal_color, aot_button.normal_color);
        assert_eq!(vm_button.pressed_color, aot_button.pressed_color);
        assert_eq!(vm_button.pressed_text_color, aot_button.pressed_text_color);
        assert_eq!(vm_button.normal_color, Color::rgb(40, 180, 70).into());
        assert_eq!(
            vm_button.pressed_text_color,
            Some(Color::rgb(255, 255, 0).into())
        );
        for name in ["accent", "pill"] {
            let native = style(&aot.world, name);
            let dynamic = style(&vm.world, name);
            assert_eq!(dynamic.layout, native.layout);
            assert_eq!(dynamic.bg_color, native.bg_color);
            assert_eq!(dynamic.text_color, native.text_color);
            assert_eq!(dynamic.border_radius, native.border_radius);
        }
        assert_eq!(style(&vm.world, "accent").layout.width, Dimension::px(20));
        assert_eq!(style(&vm.world, "pill").border_radius, Fixed::from_int(4));
        let native = aot.snapshot().unwrap().unwrap();
        let dynamic = vm.snapshot().unwrap().unwrap();
        assert_eq!(
            native.pixels().unwrap().unwrap().bytes(),
            dynamic.pixels().unwrap().unwrap().bytes()
        );
    }
}

#[test]
fn trapping_installer_discards_new_rules_and_replacements() {
    for module in compiled() {
        trapping_installer_discards_new_rules_and_replacements_with(&module);
    }
}

fn trapping_installer_discards_new_rules_and_replacements_with(module: &Module) {
    let mut vm = App::headless(64, 24);
    vm.with_default_systems();
    let id = vm.load_module(module).unwrap().id();

    assert!(vm.world.resource::<StyleSheet>().is_none());
    assert!(vm.install_module((id, "trap", 0)).is_err());
    assert!(vm.world.resource::<StyleSheet>().is_none());

    let root = vm.spawn_root().id();
    vm.install_module(id).unwrap();
    VmRuntime::mount(&mut vm.world, root, id, "panel", &[]).unwrap();
    vm.step();
    let width = style(&vm.world, "new").layout.width;
    let accent = style(&vm.world, "accent").bg_color;
    assert!(vm.install_module((id, "trap", 0)).is_err());
    vm.step();
    assert_eq!(style(&vm.world, "accent").bg_color, accent);
    assert_eq!(style(&vm.world, "new").layout.width, width);

    vm.install_module((id, "trap", 1)).unwrap();
    vm.step();
    assert_eq!(
        style(&vm.world, "accent").bg_color,
        Some(Color::rgb(255, 0, 0).into())
    );
    assert_eq!(style(&vm.world, "new").layout.width, Dimension::px(31));
}

#[test]
fn installers_reject_dynamic_class_rules() {
    for (body, diagnostic) in [
        (
            "let mut sheet = StyleSheet::default(); sheet.bind_class(\"accent\", || style!(width: 8)); app.with_style_sheet(sheet);",
            "help: build the class from a style preset with `class` or `set`",
        ),
        (
            "app.with_style_sheet(StyleSheet::new().class(\"accent\", size));",
            "the trait bound `ClassRule: From<i32>` is not satisfied",
        ),
        (
            "app.with_style_sheet(StyleSheet::new().class(\"accent\", style!(bg_color: size)));",
            "the trait bound `ThemedColor: From<i32>` is not satisfied",
        ),
    ] {
        let source =
            format!("#[install(export)] fn setup(app: &mut Setup<'_>, size: i32) {{ {body} }}");
        let Err(error) = Compiler::new().with_new_pipeline().compile_str(&source) else {
            panic!("accepted {body}");
        };
        assert!(error.to_string().contains(diagnostic), "{error}");
    }
}
