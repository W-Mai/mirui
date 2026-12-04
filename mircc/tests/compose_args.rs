use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::ui::widgets::Text;
use mirui::ui::{Children, Style};
use mirvm::{MirvmAppExt, Module, VmRuntime};

#[allow(unused)]
#[path = "fixtures/compose_args.rs"]
mod native;

fn tree(world: &World, entity: Entity, depth: usize, out: &mut Vec<String>) {
    let style = world.get::<Style>(entity).unwrap();
    let text = world
        .get::<Text>(entity)
        .map(|text| text.resolve(world.resource()).to_string());
    out.push(format!(
        "{depth} {text:?} {:?}",
        (style.layout.width, style.layout.height)
    ));
    if let Some(children) = world.get::<Children>(entity) {
        for &child in &children.0 {
            tree(world, child, depth + 1, out);
        }
    }
}

#[test]
fn native_and_vm_follow_compose_arguments_alike() {
    let source = include_str!("fixtures/compose_args.rs");
    let compiled = Compiler::new().compile_str(source).unwrap();
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();

    let mut aot = App::headless(320, 480);
    aot.with_default_widgets().with_default_systems();
    let aot_root = aot.spawn_root().id();
    let gauge = aot.add_model(native::Gauge::new()).finish();
    aot.compose(aot_root, native::panel(gauge.clone()));

    let mut vm = App::headless(320, 480);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();
    let slot = vm.module_model_slot(id, "Gauge").unwrap();

    for level in [3, 8, 1] {
        mirui::__macro_support::with_world_scope(&mut aot.world, || gauge.raise(level));
        vm.call_model_method(id, slot, "raise", &[mirvm::val::Val::i32(level)])
            .unwrap();
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        for _ in 0..2 {
            aot.step();
            vm.step();
        }
        tree(&aot.world, aot_root, 0, &mut expected);
        tree(&vm.world, vm_root, 0, &mut actual);
        assert_eq!(expected, actual, "level {level}");
    }
}
