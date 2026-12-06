use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::types::Dimension;
use mirui::ui::widgets::Text;
use mirui::ui::{Children, Style};
use mirui::{compose, ui};
use mirvm::{MirvmAppExt, Module, VmRuntime};

#[allow(unused)]
#[path = "fixtures/walk_order.rs"]
mod native;

fn tree(world: &World, entity: Entity, depth: usize, out: &mut Vec<String>) {
    let style = world.get::<Style>(entity).unwrap();
    let text = world
        .get::<Text>(entity)
        .map(|text| text.resolve(world.resource()).to_string());
    let hidden = mirui::ui::branch::is_effectively_hidden(world, entity);
    out.push(format!(
        "{depth} {text:?} {:?} {hidden}",
        style.layout.width
    ));
    if let Some(children) = world.get::<Children>(entity) {
        for &child in &children.0 {
            tree(world, child, depth + 1, out);
        }
    }
}

#[test]
fn native_and_vm_order_reactive_walk_rows_alike() {
    let source = include_str!("fixtures/walk_order.rs");
    let compiled = Compiler::new().compile_str(source).unwrap();
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();

    let mut aot = App::headless(320, 480);
    aot.with_default_widgets().with_default_systems();
    let aot_root = aot.spawn_root().id();
    let rows = aot.add_model(native::Rows::new()).finish();
    aot.compose(aot_root, native::panel(rows.clone()));

    let mut vm = App::headless(320, 480);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();
    let slot = vm.module_model_slot(id, "Rows").unwrap();

    for count in [2, 4, 1, 3, 0, 2] {
        mirui::__macro_support::with_world_scope(&mut aot.world, || rows.resize(count));
        vm.call_model_method(id, slot, "resize", &[mirvm::val::Val::i32(count)])
            .unwrap();
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        for _ in 0..2 {
            aot.step();
            vm.step();
        }
        tree(&aot.world, aot_root, 0, &mut expected);
        tree(&vm.world, vm_root, 0, &mut actual);
        assert_eq!(expected, actual, "count {count}");
    }
}

#[test]
fn dynamic_modules_reject_walk_shapes_native_builds_reject() {
    let source = include_str!("fixtures/walk_order.rs");
    let start = source.find("    ui! {").unwrap();
    for (body, expected) in [
        (
            "walk $ 0..2 with a { walk $ 0..rows.count() with b { View() } }",
            "reactive iteration directly inside a walk body needs a widget parent",
        ),
        (
            "walk $ 0..rows.count() with a { View() walk $ 0..rows.count() with b { View() } }",
            "reactive iteration directly inside a walk body needs a widget parent",
        ),
        (
            "if $ rows.count() > 0 { walk $ 0..rows.count() with b { View() } }",
            "reactive control flow directly inside a cached `if` branch needs a widget parent",
        ),
        (
            "match $ rows.count() { 0 => { walk $ 0..rows.count() with b { View() } } _ => {} }",
            "reactive control flow directly inside a reactive `match` arm needs a widget parent",
        ),
        (
            "walk $ 0..rows.count() with a by rows.count() - a { View() }",
            "`by` accepts only the loop variable",
        ),
    ] {
        let module = format!(
            "{}    ui! {{ Column () {{ {body} }} }}\n}}\n",
            &source[..start]
        );
        let error = Compiler::new().compile_str(&module).unwrap_err();
        let message = error.to_string();
        assert!(message.contains(expected), "{body}: {message}");
        assert!(
            message.contains("(line ") || message.contains("lib.rs:"),
            "{body}: {message}"
        );
    }
}

#[compose]
fn host_rows(rows: model!(native::Rows)) {
    ui! {
        walk $ 0..rows.count() with index {
            View (width: 200 + index, height: 2)
        }
    };
}

#[test]
fn a_reloaded_mount_keeps_its_position_beside_a_host_walk() {
    let module = Module::from_mrvm(
        Compiler::new()
            .compile_str(include_str!("fixtures/walk_order.rs"))
            .unwrap()
            .mrvm_bytes,
    )
    .unwrap();
    for host_first in [false, true] {
        let mut app = App::headless(320, 480);
        app.with_default_widgets().with_default_systems();
        let root = app.spawn_root().id();
        let rows = app.add_model(native::Rows::new()).finish();
        let id = VmRuntime::instantiate_module(&mut app.world, &module).unwrap();
        if host_first {
            app.compose(root, host_rows(rows.clone()));
        }
        VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
        if !host_first {
            app.compose(root, host_rows(rows.clone()));
        }
        VmRuntime::reload_module(&mut app.world, id, &module).unwrap();
        mirui::__macro_support::with_world_scope(&mut app.world, || rows.resize(4));
        app.step();

        let widths: Vec<_> = app
            .world
            .get::<Children>(root)
            .unwrap()
            .0
            .iter()
            .map(|&child| app.world.get::<Style>(child).unwrap().layout.width)
            .collect();
        let panel = widths
            .iter()
            .position(|width| !matches!(width, Dimension::Px(_)))
            .unwrap();
        let expected = if host_first { widths.len() - 1 } else { 0 };
        assert_eq!(panel, expected, "{widths:?}");
        assert_eq!(widths.len(), 5, "{widths:?}");
    }
}
