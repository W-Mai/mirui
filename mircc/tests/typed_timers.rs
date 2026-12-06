//! `#[timer]` bodies compiled by the typed pipeline: a timer with its
//! `model!` parameters and `entity!()` fires on the native schedule and
//! changes the model as the native timer does.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::MonoClock;
use mirvm::{MirvmAppExt, Val, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    #[model(export)]
    pub struct Beat {
        #[observe]
        pub n: i32,
        #[observe]
        pub seen: bool,
    }

    #[model]
    impl Beat {
        pub fn new() -> Self {
            Self { n: 0, seen: false }
        }

        pub fn add(&mut self, d: i32) {
            self.n += d;
        }

        pub fn see(&mut self) {
            self.seen = true;
        }
    }

    #[timer(every = 32, export)]
    pub fn pulse(beat: model!(Beat), e: entity!()) {
        // A labeled block, which only the typed pipeline compiles.
        let step = 'pick: {
            if beat.n() >= 3 {
                break 'pick 10;
            }
            1
        };
        let _owner = e;
        beat.add(step);
    }

    #[timer(every = 64, export)]
    pub fn slow(beat: model!(Beat)) {
        let seen = 'seen: {
            if beat.n() > 100 {
                break 'seen true;
            }
            false
        };
        if seen {
            beat.see();
        }
    }

    #[compose(export)]
    pub fn panel(beat: model!(Beat)) -> Entity {
        ui! {
            Column {
                Text (id: "n", capacity: 16, "{}", $ beat.n())
            }
        }
    }
});

#[test]
fn typed_timers_fire_on_the_native_schedule() {
    // The role lowering rejects the labeled blocks, so this compiles only
    // when the typed pipeline owns both timers.
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();

    let mut native: Headless = App::headless(80, 40);
    native.with_default_widgets().with_default_systems();
    native.add_resource(MonoClock::manual(0));
    let native_root = native.spawn_root().id();
    let beat = native.add_model(module::Beat::new()).finish();
    native.compose(native_root, module::panel(beat.clone()));
    native.add_timer(module::pulse::timer(beat.clone()));
    native.add_timer(module::slow::timer(beat.clone()));

    let mut vm: Headless = App::headless(80, 40);
    vm.with_default_widgets().with_default_systems();
    vm.add_resource(MonoClock::manual(0));
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm.module_model_slot(id, "Beat").unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();
    for name in ["pulse", "slow"] {
        let timer = vm.module_timer((id, name, slot)).unwrap();
        vm.add_timer(timer);
    }

    for ms in (0..40).map(|f| f * 16) {
        for app in [&mut native, &mut vm] {
            app.world
                .resource_mut::<MonoClock>()
                .unwrap()
                .set_ns(ms * 1_000_000);
            app.step();
        }
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "{ms} ms"
        );
        assert_eq!(
            vm.read_model_field(slot, "n").unwrap(),
            Val::i32(beat.n()),
            "{ms} ms"
        );
        assert_eq!(
            vm.read_model_field(slot, "seen").unwrap(),
            Val::bool(beat.seen()),
            "{ms} ms"
        );
    }
    assert!(beat.seen(), "the run reaches the slow timer's branch");
}
