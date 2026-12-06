//! `#[install]` bodies compiled by the typed pipeline: registrations on the
//! `Setup` (one by one or chained, behind any control flow) register the
//! module's systems and timers with their installation arguments, and a
//! style sheet built at run time installs its classes, as the native
//! installer does.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::MonoClock;
use mirui::ui::Style;
use mirvm::{MirvmAppExt, Val, VmRuntime};
use support::Headless;
use support::conformance::compile_with;

crate::dual_module!(module {
    use mirui::app::Setup;
    use mirui::ecs::Entity;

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

    #[install(export)]
    pub fn paint(app: &mut Setup<'_>, red: i32) {
        // A class field from an installation argument, and a conversion
        // spelled as a path call.
        let tint = Color::rgb(red as u8, 40, 60);
        let border: ThemedColor = core::convert::Into::into(Color::rgb(1, 2, red as u8));
        app.with_style_sheet(
            StyleSheet::new()
                .class("tinted", style!(bg_color: tint, width: 12, height: 6))
                .class("framed", style!(border_color: border, border_width: 1)),
        );
    }

    #[compose(export)]
    pub fn panel() -> Entity {
        ui! {
            Row () {
                View (id: "tinted", class: "tinted")
                View (id: "framed", class: "framed", width: 4, height: 4)
            }
        }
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
fn typed_installers_install_run_time_style_sheets_like_native() {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    for red in [0, 200] {
        let mut native: Headless = App::headless(40, 20);
        native.with_default_systems();
        let root = native.spawn_root().id();
        native.compose(root, module::panel());
        native.install(module::paint(red));

        let mut vm: Headless = App::headless(40, 20);
        vm.with_default_systems();
        let root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, root, id, "panel", &[]).unwrap();
        vm.install_module((id, "paint", red)).unwrap();

        native.step();
        vm.step();
        for name in ["tinted", "framed"] {
            let style = |app: &Headless| {
                app.world
                    .get::<Style>(app.world.find_by_id(name).unwrap())
                    .unwrap()
                    .clone()
            };
            let (a, b) = (style(&native), style(&vm));
            assert_eq!(b.bg_color, a.bg_color, "{name}, red {red}");
            assert_eq!(b.border_color, a.border_color, "{name}, red {red}");
            assert_eq!(b.layout, a.layout, "{name}, red {red}");
        }
        assert_eq!(
            vm.world
                .get::<Style>(vm.world.find_by_id("tinted").unwrap())
                .unwrap()
                .bg_color,
            Some(mirui::types::Color::rgb(red as u8, 40, 60).into())
        );
    }
}
