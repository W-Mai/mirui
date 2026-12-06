//! `walk` in a typed `#[compose]`: without `$` the range is read once and
//! the rows are built in place; with `$` the rows follow the count, reused
//! by index as the native expansion reuses them. The loop variable takes
//! the range's integer type and start; rows of a walk or an arm of an `if`
//! hold walks of their own.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirvm::{MirvmAppExt, Module, Val, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    #[model(export)]
    pub struct Rows {
        #[observe]
        pub count: i32,
        #[observe]
        pub small: u8,
    }

    #[model]
    impl Rows {
        pub fn new() -> Self {
            Self { count: 2, small: 1 }
        }

        pub fn resize(&mut self, count: i32) {
            self.count = count;
            self.small = count as u8;
        }
    }

    #[compose(export)]
    pub fn panel(rows: model!(Rows)) -> Entity {
        let offset = 3;
        ui! {
            Column (id: "panel") {
                Column (id: "once") {
                    walk 0..rows.count() with index {
                        View (width: 10 + index, height: 2)
                    }
                    walk 2..=4 with index {
                        View (width: 20 + index + offset, height: 2)
                    }
                    walk 0u8..rows.small() with index {
                        Text (capacity: 8, "{}", index)
                    }
                }
                Column (id: "live") {
                    walk $ 0..rows.count() with index {
                        View (width: 30 + index, height: ${ 1 + rows.count() })
                    }
                    walk $ 1..=rows.count() with index by index {
                        View (width: 40 + index, height: 2)
                    }
                    walk $ 0..rows.small() with index {
                        Text (capacity: 8, "{}", index)
                    }
                }
                Column (id: "nested") {
                    walk 0..2 with group {
                        walk $ 0..rows.count() with index {
                            View (width: 50 + group * 10 + index, height: 2)
                        }
                        View (width: 70 + group, height: 2)
                    }
                    if offset > 1 {
                        walk $ 0..rows.count() with index {
                            View (width: 80 + index, height: 2)
                        }
                    }
                    walk $ 0..rows.count() with group {
                        Column (width: 90 + group) {
                            walk $ 0..rows.count() with index {
                                View (width: 100 + group * 10 + index, height: 2)
                            }
                        }
                    }
                }
            }
        }
    }
});

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#walk_count")
            .is_some(),
        "the typed pipeline owns `panel`"
    );
    module
}

#[test]
fn walks_build_and_follow_their_rows_like_native() {
    let module = typed_module();
    let mut native: Headless = App::headless(320, 480);
    native.with_default_widgets().with_default_systems();
    let native_root = native.spawn_root().id();
    let rows = native.add_model(module::Rows::new()).finish();
    native.compose(native_root, module::panel(rows.clone()));

    let mut vm: Headless = App::headless(320, 480);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm.module_model_slot(id, "Rows").unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();

    for count in [2, 4, 1, 3, 0, 2] {
        mirui::__macro_support::with_world_scope(&mut native.world, || rows.resize(count));
        vm.call_model_method(id, slot, "resize", &[Val::i32(count)])
            .unwrap();
        for _ in 0..2 {
            native.step();
            vm.step();
        }
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "count {count}"
        );
    }
}

#[test]
fn walks_native_code_cannot_run_alike_are_rejected() {
    for (body, expected) in [
        (
            "ui! { Column () { walk $ 0..3 with a by a + 1 { View () } } }",
            "`by` accepts only the loop variable",
        ),
        (
            "let items = [1, 2]; ui! { Column () { walk items with a { View () } } }",
            "iterates an integer range",
        ),
        (
            "let start = 1; ui! { Column () { walk start..3 with a { View () } } }",
            "starts its range at an integer literal",
        ),
        (
            "ui! { walk $ 0..3 with a { View () } }",
            "needs a widget around it",
        ),
        (
            "ui! { Column () { walk $ 0..3 with a { View () walk $ 0..a with b { View () } } } }",
            "reactive iteration directly inside a walk body needs a widget parent",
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
