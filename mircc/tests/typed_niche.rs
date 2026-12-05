//! `ui!(compose Name ..)` instances in a typed `#[compose]`: each expands
//! into a `View` holding the declaration's template, its parameters given
//! the instance's arguments (a `$` one for a `prop!` parameter) or their
//! defaults, each `@@slot` holding the instance's `@slot` fill or the
//! slot's default, and the instance's other children after the template.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::app::Setup;

    #[model]
    pub struct Shelf {
        #[observe]
        pub online: bool,
    }

    #[model]
    impl Shelf {
        pub fn new() -> Self {
            Self { online: false }
        }

        pub fn toggle(&mut self) {
            self.online = !self.online;
        }
    }

    const GAP: i32 = 2;

    ui!(compose PlainCard {
        @@header @@body @@footer
    });

    ui!(compose NestedCard {
        Column (grow: 1) {
            View (height: 20) {
                @@header
            }
            View (grow: 1) {
                @@body {
                    Text ("Default body")
                }
            }
        }
    });

    ui!(compose Sized(pad: i32, wide: bool, title: &'static str) {
        View (width: pad * 4 + title.len() as i32, height: if wide { 30 } else { 10 }, row_gap: GAP) {
            @@body
        }
    });

    ui!(compose Status(rows: prop!(i32)) {
        Column (height: 92) {
            View (width: 8, height: ${ rows.get() })
            PlainCard () {
                @body {
                    View (height: $ rows.get() * 2)
                    @@body
                }
            }
        }
    });

    ui!(compose Forward(rows: prop!(i32)) {
        Status (rows: rows)
    });

    #[install(export)]
    pub fn setup(app: &mut Setup<'_>) {
        app.with_widget(ui!(compose PlainCard));
        app.with_widget(ui!(compose NestedCard));
        app.with_widget(ui!(compose Sized));
        app.with_widget(ui!(compose Status));
        app.with_widget(ui!(compose Forward));
    }

    #[compose(export)]
    pub fn panel(shelf: model!(Shelf), k: i32) -> Entity {
        ui! {
            Column (gap: 2) {
                PlainCard () {
                    @body {
                        Text ("body content")
                    }
                    @footer {
                        View (height: k)
                    }
                }
                NestedCard (height: 60) {
                    @header {
                        Text ("title")
                    }
                }
                Sized (pad: k + 1, wide: true) {
                    @body {
                        View (height: 3)
                    }
                    View (height: 5)
                }
                Sized (pad: 2, wide: false, title: "abc") {}
                Status (rows: ${ if shelf.online() { 12 } else { 4 } }) {
                    @body {
                        View (width: k, height: 2)
                    }
                }
                Forward (rows: 3)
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
            .find_function("panel#spawn")
            .is_some(),
        "the typed pipeline owns `panel`"
    );
    module
}

#[test]
fn instances_build_the_native_tree() {
    let module = typed_module();
    for k in [1, 6] {
        let mut native: Headless = App::headless(320, 480);
        native.with_default_widgets().with_default_systems();
        native.install(module::setup);
        let native_root = native.spawn_root().id();
        let shelf = native.add_model(module::Shelf::new()).finish();
        native.compose(native_root, module::panel(shelf.clone(), k));

        let mut vm: Headless = App::headless(320, 480);
        vm.with_default_widgets().with_default_systems();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        vm.install_module(id).unwrap();
        VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[Val::i32(k)]).unwrap();
        let slot = vm.module_model_slot(id, "Shelf").unwrap();

        for round in 0..3 {
            if round > 0 {
                mirui::__macro_support::with_world_scope(&mut native.world, || shelf.toggle());
                vm.call_model_method(id, slot, "toggle", &[]).unwrap();
            }
            native.step();
            vm.step();
            assert_eq!(
                dump_tree(&native.world, native_root),
                dump_tree(&vm.world, vm_root),
                "{k} round {round}"
            );
        }
    }
}
