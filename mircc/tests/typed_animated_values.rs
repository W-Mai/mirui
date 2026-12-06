//! `animated!` values of each layout the typed pipeline binds (`Color`,
//! `Fixed`, `Dimension`, `u8` and `i32`), read with `.get()` in reactive
//! bindings, follow the native tween at rest, mid-flight and settled.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::MonoClock;
use mirvm::{MirvmAppExt, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    #[model(export)]
    pub struct Level {
        #[observe]
        pub on: bool,
    }

    #[model]
    impl Level {
        pub fn new() -> Self {
            Self { on: false }
        }

        pub fn set(&mut self, on: bool) {
            self.on = on;
        }
    }

    #[compose(export)]
    pub fn panel(level: model!(Level)) -> Entity {
        let slow = Transition::tween(160, &mirui::anim::ease::LINEAR);
        let tint = animated!(
            slow,
            if level.on() { Color::rgb(250, 40, 10) } else { Color::rgb(10, 40, 250) }
        );
        let grow = animated!(SNAPPY, if level.on() { Fixed::from_int(40) } else { Fixed::from_int(8) });
        let tall = animated!(slow, if level.on() { Dimension::px(30) } else { Dimension::px(6) });
        let alpha = animated!(slow, if level.on() { 255u8 } else { 0u8 });
        let count = animated!(slow, if level.on() { 900 } else { 100 });
        ui! {
            Column (frame: (120, 80)) {
                View (
                    id: "box",
                    bg_color: ${ tint.get() },
                    width: ${ Dimension::Px(grow.get()) },
                    height: ${ tall.get() },
                )
                Text (id: "alpha", capacity: 8, "{}", $ alpha.get())
                Text (id: "count", capacity: 8, "{}", $ count.get())
            }
        }
    }
});

fn tick(app: &mut Headless) {
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(16);
    app.step();
}

#[test]
fn animated_values_follow_the_native_tween() {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();

    let mut native: Headless = App::headless(120, 80);
    native.with_default_widgets().with_default_systems();
    native.world.insert_resource(MonoClock::manual(0));
    let native_root = native.spawn_root().id();
    let level = native.add_model(module::Level::new()).finish();
    native.compose(native_root, module::panel(level.clone()));

    let mut vm: Headless = App::headless(120, 80);
    vm.with_default_widgets().with_default_systems();
    vm.world.insert_resource(MonoClock::manual(0));
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm.module_model_slot(id, "Level").unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();

    let mut seen = Vec::new();
    for frame in 0..24 {
        if frame == 2 {
            level.set(true);
            vm.call_model_method(id, slot, "set", &[mirvm::Val::bool(true)])
                .unwrap();
        }
        tick(&mut native);
        tick(&mut vm);
        let tree = dump_tree(&native.world, native_root);
        assert_eq!(tree, dump_tree(&vm.world, vm_root), "frame {frame}");
        seen.push(tree);
    }
    // The values move through intermediate frames before they settle.
    seen.dedup();
    assert!(seen.len() > 4, "{} distinct frames", seen.len());
}

#[test]
fn animated_values_are_read_with_get_and_animatable() {
    for (body, expected) in [
        (
            "let v = animated!(SNAPPY, 1); ui! { Text (\"{}\", v) }",
            "help: read the moving value with `v.get()`",
        ),
        (
            "let v = animated!(SNAPPY, true); ui! { Text (\"{}\", v.get()) }",
            "the trait bound `bool: Animatable` is not satisfied",
        ),
    ] {
        let source = format!("#[compose(export)] fn panel() -> Entity {{ {body} }}");
        let Err(error) = Compiler::new().with_new_pipeline().compile_str(&source) else {
            panic!("accepted {body}");
        };
        let error = error.to_string();
        assert!(error.contains(expected), "{body}: {error}");
    }
}
