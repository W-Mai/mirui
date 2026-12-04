use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::ui::{Children, ComputedRect, Style};
use mirvm::{MirvmAppExt, Module, VmRuntime};

#[allow(unused)]
#[path = "fixtures/compose_style_params.rs"]
mod native;

fn tree(world: &World, entity: Entity, depth: usize, out: &mut Vec<String>) {
    let style = world.get::<Style>(entity).unwrap();
    let rect = world.get::<ComputedRect>(entity).map(|rect| rect.0);
    out.push(format!("{depth} {rect:?} {:?}", style.border_radius));
    if let Some(children) = world.get::<Children>(entity) {
        for &child in &children.0 {
            tree(world, child, depth + 1, out);
        }
    }
}

#[test]
fn native_and_vm_style_widgets_from_runtime_parameters_alike() {
    let source = include_str!("fixtures/compose_style_params.rs");
    let compiled = Compiler::new().compile_str(source).unwrap();
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();

    let mut aot = App::headless(320, 480);
    aot.with_default_widgets().with_default_systems();
    let aot_root = aot.spawn_root().id();
    aot.compose(aot_root, native::panel(4));

    let mut vm = App::headless(320, 480);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(
        &mut vm.world,
        vm_root,
        id,
        "panel",
        &[mirvm::val::Val::i32(4)],
    )
    .unwrap();

    let mut expected = Vec::new();
    let mut actual = Vec::new();
    for _ in 0..2 {
        aot.step();
        vm.step();
    }
    tree(&aot.world, aot_root, 0, &mut expected);
    tree(&vm.world, vm_root, 0, &mut actual);
    assert_eq!(expected, actual);
}
