//! Calls of the module's own `#[compose]` functions in a typed `ui!` tree.
//! Given values, the callee is mounted with them, read once; given a live
//! `prop!` value (`$ value`, or a `prop!` parameter that is live itself),
//! it follows the caller's value as the native `Prop` does.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirvm::{MirvmAppExt, Module, Val, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    #[model(export)]
    pub struct Gauge {
        #[observe]
        pub level: i32,
    }

    #[model]
    impl Gauge {
        pub fn new() -> Self {
            Self { level: 3 }
        }

        pub fn raise(&mut self, level: i32) {
            self.level = level;
        }
    }

    #[compose]
    fn bar(width: prop!(i32), height: i32) -> Entity {
        ui! {
            Column (height: 20) {
                View (width: ${ width }, height: height)
                View (width: ${ width.get() + 1 }, height: 1)
                if $ width.get() > 5 {
                    Text ("high", height: 1)
                }
            }
        }
    }

    #[compose]
    fn forward(width: prop!(i32)) -> Entity {
        ui! {
            Column (height: 40) {
                bar (width, 2)
                bar ($ width, 3)
                bar (${ width.get() * 2 }, 4)
            }
        }
    }

    #[compose]
    fn labelled(gauge: model!(Gauge), tint: Color, gap: i32) -> Entity {
        let wide = gap * 2;
        ui! {
            Row (height: 10, bg_color: tint) {
                Text (capacity: 16, "{} {}", $ gauge.level(), wide)
            }
        }
    }

    #[compose(export)]
    pub fn panel(gauge: model!(Gauge)) -> Entity {
        let base = 4;
        let tint = Color::rgb(1, 2, 3);
        ui! {
            Column (height: 400) {
                bar (base, 5)
                bar (gauge.level(), 6)
                bar ($ gauge.level(), 7)
                bar (${ gauge.level() + 10 }, 8)
                forward (9)
                forward ($ gauge.level())
                labelled (gauge, tint, gauge.level())
                walk 0..2 with index {
                    bar ($ gauge.level() + index, 2)
                    bar (index, base)
                }
                Column () {
                    walk $ 0..gauge.level() with index {
                        bar (index, 1)
                    }
                }
            }
        }
    }
});

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    let view = module.view().unwrap();
    for f in ["panel#compose_arg", "bar#spawn", "labelled#spawn"] {
        assert!(
            view.find_function(f).is_some(),
            "the typed pipeline owns {f}"
        );
    }
    module
}

#[test]
fn compose_calls_follow_their_arguments_like_native() {
    let module = typed_module();
    let mut native: Headless = App::headless(320, 480);
    native.with_default_widgets().with_default_systems();
    let native_root = native.spawn_root().id();
    let gauge = native.add_model(module::Gauge::new()).finish();
    native.compose(native_root, module::panel(gauge.clone()));

    let mut vm: Headless = App::headless(320, 480);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm.module_model_slot(id, "Gauge").unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();

    for level in [3, 8, 1, 0, 5] {
        mirui::__macro_support::with_world_scope(&mut native.world, || gauge.raise(level));
        vm.call_model_method(id, slot, "raise", &[Val::i32(level)])
            .unwrap();
        for _ in 0..2 {
            native.step();
            vm.step();
        }
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "level {level}"
        );
    }
}

#[test]
fn compose_calls_native_code_cannot_run_alike_are_rejected() {
    let callee = "#[compose] fn bar(width: prop!(i32), height: i32) -> Entity { ui! { View (width: ${ width }, height: height) } }
        #[compose] fn counted(width: prop!(i32)) -> Entity { let w = width.get(); ui! { View (width: w) } }";
    for (body, expected) in [
        (
            "ui! { Column () { bar (1, 2) { View () } } }",
            "takes no children",
        ),
        (
            "ui! { Column () { bar (1, $ m.level()) } }",
            "`height` is not a `prop!` parameter",
        ),
        (
            "ui! { Column () { bar ($ m.level(), m.level()) } }",
            "`height` is read again by each of its values",
        ),
        (
            "ui! { Column () { counted ($ m.level()) } }",
            "which declares `let` bindings",
        ),
        (
            "ui! { Column () { bar (1) } }",
            "this function takes 2 arguments but 1 argument was supplied",
        ),
    ] {
        let source = format!(
            "#[model] pub struct M {{ #[observe] pub level: i32 }}
            #[model] impl M {{ pub fn new() -> Self {{ Self {{ level: 1 }} }} }}
            {callee}
            #[compose(export)] fn panel(m: model!(M)) -> Entity {{ {body} }}"
        );
        let Err(error) = Compiler::new().with_new_pipeline().compile_str(&source) else {
            panic!("accepted {body}");
        };
        let error = error.to_string();
        assert!(error.contains(expected), "{body}: {error}");
    }
}
