use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::ui::widgets::Text;
use mirui::ui::{Children, Style};
use mirvm::{MirvmAppExt, Module, VmRuntime};

#[allow(unused)]
#[path = "fixtures/walk_order.rs"]
mod native;

fn tree(world: &World, entity: Entity, depth: usize, out: &mut Vec<String>) {
    let style = world.get::<Style>(entity).unwrap();
    let text = world
        .get::<Text>(entity)
        .map(|text| text.resolve(world.resource()).to_string());
    out.push(format!("{depth} {text:?} {:?}", style.layout.width));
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
