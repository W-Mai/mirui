//! Names the native `#[model]` expansion defines next to a model, in a
//! typed `#[compose]`: a helper takes the model as `&NameHandle`, the type
//! of a `model!(Name)` parameter, and the snapshot types can be named.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    #[allow(unused_imports)]
    pub use self::{MeterDerivedSnapshot as _Derived, MeterObservedSnapshot as _Observed};

    #[model]
    pub struct Meter {
        #[observe]
        pub n: i32,
    }

    #[model]
    impl Meter {
        pub fn new() -> Self {
            Self { n: 1 }
        }

        pub fn bump(&mut self) {
            self.n += 2;
        }

        #[observe]
        pub fn twice(&self) -> i32 {
            self.n * 2
        }
    }

    fn width_of(m: &MeterHandle, k: i32) -> i32 {
        m.n() * 3 + m.twice() + k
    }

    #[compose(export)]
    pub fn meter(m: model!(Meter), k: i32) -> Entity {
        ui! {
            Column {
                View (height: 4, width: $ width_of(&m, k))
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
            .find_function("meter#spawn")
            .is_some(),
        "the typed pipeline owns `meter`"
    );
    module
}

#[test]
fn handle_parameters_read_the_model_like_native() {
    let module = typed_module();
    for k in [0, 5] {
        let mut native: Headless = App::headless(80, 40);
        native.with_default_widgets().with_default_systems();
        let native_root = native.spawn_root().id();
        let meter = native.add_model(module::Meter::new()).finish();
        native.compose(native_root, module::meter(meter.clone(), k));

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_widgets().with_default_systems();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "meter", &[Val::i32(k)]).unwrap();
        let slot = vm.module_model_slot(id, "Meter").unwrap();

        for round in 0..3 {
            if round > 0 {
                mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
                vm.call_model_method(id, slot, "bump", &[]).unwrap();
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
