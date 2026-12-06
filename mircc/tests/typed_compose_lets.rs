//! `let` statements before the `ui!` of a typed `#[compose]`: they run
//! once when the compose is mounted, as the native function body does, and
//! the tree reads their values in static attributes, `$` bindings, text and
//! handlers. Only the locals the tree reads are kept for it.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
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

        pub fn add(&mut self, d: i32) {
            self.n += d;
        }
    }

    fn doubled(v: i32) -> i32 {
        v * 2
    }

    #[compose(export)]
    pub fn meter(m: model!(Meter), k: i32) -> Entity {
        let base = doubled(k) + 3;
        let (wide, tall) = (base + 10, k + 4);
        let start = m.n();
        let label = if k > 2 { "big" } else { "small" };
        let unused = doubled(label.len() as i32);
        let step = k * 10 + unused - unused;
        ui! {
            Column {
                View (id: "fixed", width: base, height: tall)
                View (id: "live", height: 4, width: $ m.n() * 3 + wide)
                Text (id: "label", capacity: 32, "{} {} {}", label, start, base)
                Button (id: "go", "go") on Tap { m.add(step); }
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
fn lets_run_once_at_mount_like_native() {
    let module = typed_module();
    for k in [0, 5] {
        let mut native: Headless = App::headless(120, 60);
        native.with_default_widgets().with_default_systems();
        let native_root = native.spawn_root().id();
        let meter = native.add_model(module::Meter::new()).finish();
        native.compose(native_root, module::meter(meter.clone(), k));

        let mut vm: Headless = App::headless(120, 60);
        vm.with_default_widgets().with_default_systems();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "meter", &[Val::i32(k)]).unwrap();
        let slot = vm.module_model_slot(id, "Meter").unwrap();

        for round in 0..3 {
            if round > 0 {
                mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
                vm.call_model_method(id, slot, "bump", &[]).unwrap();
                support::tap(&mut native, "go");
                support::tap(&mut vm, "go");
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
