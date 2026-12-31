//! `@` values in a typed `#[compose]`: each is applied through its prop in
//! the widget's layout binding, with the sizes it reads merged with the
//! widget's other `@` values, as the native expansion applies them, and
//! follows those sizes as they change. Like the native `fn` it is, a `@`
//! value reads no local of the compose.

use crate::support;
use mircc::Compiler;
use mirui::app::App;
use mirvm::{MirvmAppExt, Module, Val, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    #[model(export)]
    pub struct Size {
        #[observe]
        pub wide: i32,
    }

    #[model]
    impl Size {
        pub fn new() -> Self {
            Self { wide: 120 }
        }

        pub fn resize(&mut self, wide: i32) {
            self.wide = wide;
        }
    }

    const GAP: i32 = 4;

    #[compose(export)]
    pub fn panel(size: model!(Size)) -> Entity {
        ui! {
            Column (id: "panel", frame: (240, 200)) {
                Row (id: "box_a", width: ${ size.wide() }, height: 30) {}
                Column (id: "box_b", width: 60, height: ${ size.wide() / 4 }) {}
                View (
                    id: "half",
                    height: 8,
                    width: @(id(panel).width) { panel.width / 2 },
                )
                View (
                    id: "both",
                    width: @(id(box_a).width, id(box_b).height) { box_a.width + box_b.height },
                    height: @(id(box_b).height as tall) { tall - Fixed::from_int(GAP) },
                )
                Column (id: "inner", width: 100, height: 60) {
                    View (
                        id: "from_parent",
                        width: @parent.width { parent.width - Fixed::from_int(GAP * 2) },
                        height: @width { width / 2 },
                    )
                }
            }
        }
    }
});

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new(), module::SOURCE).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#layout")
            .is_some(),
        "the typed pipeline owns `panel`"
    );
    module
}

#[test]
fn layout_values_follow_the_sizes_they_read_like_native() {
    let module = typed_module();
    let mut native: Headless = App::headless(320, 240);
    let native_root = native.spawn_root().id();
    let size = native.add_model(module::Size::new()).finish();
    native.compose(native_root, module::panel(size.clone()));

    let mut vm: Headless = App::headless(320, 240);
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm.module_model_slot(id, "Size").unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();

    for wide in [120, 160, 80, 200] {
        mirui::__macro_support::with_world_scope(&mut native.world, || size.resize(wide));
        vm.call_model_method(id, slot, "resize", &[Val::i32(wide)])
            .unwrap();
        for step in 0..3 {
            native.step();
            vm.step();
            assert_eq!(
                dump_tree(&native.world, native_root),
                dump_tree(&vm.world, vm_root),
                "wide {wide}, step {step}"
            );
        }
    }
}

#[test]
fn layout_values_native_code_rejects_are_rejected() {
    for (body, expected) in [
        (
            "ui! { Column (id: \"p\") { View (width: @(id(p).width) { true }) } }",
            "Dimension",
        ),
        (
            "ui! { Column (id: \"p\") { View (width: @(id(p).width) { q.width }) } }",
            "q",
        ),
        (
            "let gap = 2; ui! { Column (id: \"p\") { View (width: @(id(p).width) { p.width - Fixed::from_int(gap) }) } }",
            "gap",
        ),
        (
            "ui! { Column { View (width: @width { width / 2 }) } }",
            "cannot depend on its own `@width`",
        ),
        (
            "ui! { Column { View (height: @height { height / 2 }) } }",
            "cannot depend on its own `@height`",
        ),
        (
            "ui! { Column { View (frame: @width { width }) } }",
            "`frame` cannot depend on its own",
        ),
    ] {
        let source = format!("#[compose(export)] fn panel() -> Entity {{ {body} }}");
        let Err(error) = Compiler::new().compile_str(&source) else {
            panic!("accepted {body}");
        };
        let error = error.to_string();
        assert!(error.contains(expected), "{body}: {error}");
    }
}
