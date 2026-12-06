//! `#[install]` bodies compiled by the typed pipeline: registrations on the
//! `Setup` (one by one or chained, behind any control flow) register the
//! module's systems and timers with their installation arguments as the
//! native installer does.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::MonoClock;
use mirvm::{MirvmAppExt, Val};
use support::Headless;
use support::conformance::compile_with;

crate::dual_module!(module {
    use mirui::app::Setup;

    #[model(export)]
    pub struct Count {
        #[observe]
        pub n: i32,
    }

    #[model]
    impl Count {
        pub fn new() -> Self {
            Self { n: 0 }
        }

        pub fn add(&mut self, d: i32) {
            self.n += d;
        }
    }

    #[system]
    fn small(count: model!(Count)) {
        count.add(1);
    }

    #[system]
    fn big(count: model!(Count)) {
        count.add(100);
    }

    #[timer(every = 32)]
    fn tick(count: model!(Count)) {
        count.add(1000);
    }

    #[install(export)]
    pub fn setup(app: &mut Setup<'_>, count: model!(Count), level: i32) {
        // A labeled block, which only the typed pipeline compiles.
        let big_one = 'pick: {
            if level > 2 {
                break 'pick true;
            }
            false
        };
        if big_one {
            app.add_system(big::system(count.clone()))
                .add_system(small::system(count.clone()));
        } else {
            app.add_system(small::system(count.clone()));
        }
        app.add_timer(tick::timer(count.clone()));
    }
});

#[test]
fn typed_installers_register_like_native() {
    // The role lowering rejects the labeled block, so this compiles only
    // when the typed pipeline owns the installer.
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    for level in [1, 5] {
        let mut native: Headless = App::headless(20, 20);
        native.with_default_systems();
        native.add_resource(MonoClock::manual(0));
        let count = native.add_model(module::Count::new()).finish();
        native.install(module::setup(count.clone(), level));

        let mut vm: Headless = App::headless(20, 20);
        vm.with_default_systems();
        vm.add_resource(MonoClock::manual(0));
        let id = vm.load_module(&module).unwrap().id();
        vm.install_module((id, level)).unwrap();
        let slot = vm.module_model_slot(id, "Count").unwrap();

        for ms in [0u64, 16, 32, 48, 64, 96] {
            for app in [&mut native, &mut vm] {
                app.world
                    .resource_mut::<MonoClock>()
                    .unwrap()
                    .set_ns(ms * 1_000_000);
                app.step();
            }
            assert_eq!(
                vm.read_model_field(slot, "n").unwrap(),
                Val::i32(count.n()),
                "level {level}, {ms} ms"
            );
        }
        assert!(count.n() > 1000, "the timer fired");
    }
}

#[test]
fn installer_style_sheets_are_reported_with_a_help() {
    let source = r#"
        #[install(export)]
        fn setup(app: &mut Setup<'_>) {
            app.with_style_sheet(StyleSheet::new());
        }
    "#;
    let error = Compiler::new()
        .with_new_pipeline()
        .compile_str(source)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("`with_style_sheet` is not supported in dynamic module installers yet")
            && error.contains("help: give the widgets their styles"),
        "{error}"
    );
}
