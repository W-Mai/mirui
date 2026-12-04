use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::input::event::gesture::GestureEvent;
use mirui::types::Fixed;
use mirui::ui::widgets::Text;
use mirui::ui::{Children, ComputedRect, IdMap, Style};
use mirvm::{MirvmAppExt, Module, VmRuntime};

#[allow(unused)]
#[path = "fixtures/slot_parity.rs"]
mod native;

fn tree(world: &World, entity: Entity, depth: usize, out: &mut Vec<String>) {
    let style = world.get::<Style>(entity).unwrap();
    let text = world
        .get::<Text>(entity)
        .map(|text| text.resolve(world.resource()).to_string());
    let rect = world.get::<ComputedRect>(entity).map(|rect| rect.0);
    out.push(format!(
        "{depth} {rect:?} {text:?} {:?} {:?}",
        style.layout.direction, style.border_radius
    ));
    if let Some(children) = world.get::<Children>(entity) {
        for &child in &children.0 {
            tree(world, child, depth + 1, out);
        }
    }
}

#[test]
fn native_and_vm_build_the_same_slot_tree() {
    let source = include_str!("fixtures/slot_parity.rs");
    let compiled = Compiler::new().compile_str(source).unwrap();
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();

    let mut aot = App::headless(320, 480);
    aot.with_default_widgets().with_default_systems();
    aot.install(native::setup);
    let aot_root = aot.spawn_root().id();
    let shelf = aot.add_model(native::Shelf::new()).finish();
    aot.compose(aot_root, native::panel(shelf));

    let mut vm = App::headless(320, 480);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    vm.install_module(id).unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();

    let compare = |aot: &mut App<_, _>, vm: &mut App<_, _>| {
        aot.step();
        vm.step();
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        tree(&aot.world, aot_root, 0, &mut expected);
        tree(&vm.world, vm_root, 0, &mut actual);
        assert_eq!(expected, actual);
        expected
    };
    let before = compare(&mut aot, &mut vm);
    assert!(before.iter().any(|node| node.contains("Standby / 4")));

    for app in [&mut aot, &mut vm] {
        let button = app
            .world
            .resource::<IdMap>()
            .unwrap()
            .get("toggle")
            .unwrap();
        mirui::__macro_support::dispatch_entity_gesture(
            &mut app.world,
            &GestureEvent::Tap {
                x: Fixed::ONE,
                y: Fixed::ONE,
                target: button,
            },
            1,
        )
        .unwrap();
    }
    let after = compare(&mut aot, &mut vm);
    assert!(after.iter().any(|node| node.contains("Online / 12")));
}
