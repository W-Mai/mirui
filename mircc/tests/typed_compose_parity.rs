//! `#[compose]` trees the typed pipeline compiles build the same widgets
//! as the native expansion: each widget spawned through its described
//! callable and each static property applied through the prop's.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::types::Fixed;
use mirui::types::transform::Transform;
use mirui::ui::Children;
use mirui::ui::widgets::WidgetTransform;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{Dual, compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::types::transform::Transform;

    #[compose(export)]
    pub fn panel() -> Entity {
        ui! {
            Column {
                View (transform: Transform::translate(Fixed::from_int(3), Fixed::from_int(4))) {
                    Row
                }
                Scroll (transform: Transform::scale(Fixed::ONE, Fixed::from_int(2))) {
                    Stack
                    Spacer
                }
            }
        }
    }

    #[compose(export)]
    pub fn shifted(dx: i32, wide: bool) -> Entity {
        ui! {
            Row (transform: Transform::translate(Fixed::from_int(dx), Fixed::ZERO)) {
                View (transform: Transform::scale(Fixed::from_int(if wide { 2 } else { 1 }), Fixed::ONE))
            }
        }
    }
});

fn typed() -> Compiler {
    Compiler::new().with_new_pipeline()
}

/// The transform props put on every widget under `root`, depth first.
fn transforms(world: &World, root: Entity) -> Vec<Option<Transform>> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        out.push(world.get::<WidgetTransform>(entity).map(|t| t.0));
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    out
}

fn has_function(module: &Module, name: &str) -> bool {
    module.view().unwrap().find_function(name).is_some()
}

#[test]
fn a_static_tree_matches_native() {
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    // The typed pipeline built the blueprint.
    assert!(has_function(&module, "panel#spawn"));
    let mut dual =
        Dual::with_compiler(&typed(), module::SOURCE, "panel", (120, 90), |app, root| {
            app.compose(root, module::panel());
        });
    dual.same("mounted");
    let expected = transforms(&dual.native.world, dual.native_root);
    let moved = Transform::translate(Fixed::from_int(3), Fixed::from_int(4));
    assert!(expected.contains(&Some(moved)), "{expected:?}");
    assert_eq!(expected, transforms(&dual.vm.world, dual.vm_root));
}

#[test]
fn forwarded_parameters_match_native() {
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    assert!(has_function(&module, "shifted#prop"));
    for (dx, wide) in [(5, true), (-2, false)] {
        let mut native: Headless = App::headless(80, 40);
        native.with_default_widgets();
        let native_root = native.spawn_root().id();
        native.compose(native_root, module::shifted(dx, wide));
        native.step();

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_widgets();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        let args = [Val::i32(dx), Val::bool(wide)];
        VmRuntime::mount(&mut vm.world, vm_root, id, "shifted", &args).unwrap();
        vm.step();

        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "{dx} {wide}"
        );
        assert_eq!(
            transforms(&native.world, native_root),
            transforms(&vm.world, vm_root),
            "{dx} {wide}"
        );
    }
}
