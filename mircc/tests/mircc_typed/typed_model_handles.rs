//! Model handles held as values in typed code: a module component holding
//! a `model!(Board)`, a `&BoardHandle` parameter and result, and an owned
//! child's handle bound to a local, with mutating methods called through
//! each, as native code calls them on its handles.

use crate::support;
use mircc::Compiler;
use mirui::app::App;
use mirvm::{MirvmAppExt, Module, Val, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

#[path = "../fixtures/typed_model_handles.rs"]
mod native;

const SOURCE: &str = include_str!("../fixtures/typed_model_handles.rs");

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new(), SOURCE).unwrap_or_else(|e| panic!("{e}"));
    let view = module.view().unwrap();
    assert!(
        view.find_function("panel#component").is_some(),
        "the typed pipeline owns `panel`"
    );
    module
}

#[test]
fn handles_held_as_values_reach_the_model_like_native() {
    let module = typed_module();
    for k in [0, 4] {
        let mut aot: Headless = App::headless(80, 40);
        let aot_root = aot.spawn_root().id();
        let board = aot.add_model(native::Board::new()).finish();
        aot.compose(aot_root, native::panel(board.clone(), k));
        aot.add_system(native::taps::system(board.clone()));

        let mut vm: Headless = App::headless(80, 40);
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        let slot = vm.module_model_slot(id, "Board").unwrap();
        VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[Val::i32(k)]).unwrap();
        let system = vm.module_system((id, "taps", slot)).unwrap();
        vm.add_system(system);

        for frame in 0..10 {
            aot.step();
            vm.step();
            assert_eq!(
                dump_tree(&aot.world, aot_root),
                dump_tree(&vm.world, vm_root),
                "k {k}, frame {frame}"
            );
        }
    }
}

mod host_singleton_ext {
    use mirui::prelude::*;

    #[model(export, namespace = "device_hub")]
    pub struct PanelCtrl {
        #[observe]
        pub brightness: u8,
        #[observe]
        pub label: String,
    }

    #[model]
    impl PanelCtrl {
        pub fn set_brightness(&mut self, value: u8) {
            self.brightness = value;
        }
        pub fn set_label(&mut self, value: String) {
            self.label = value;
        }
    }

    #[model(export, singleton, namespace = "device_hub")]
    pub struct DeviceHub {
        #[observe]
        pub muted: bool,
        #[observe]
        pub ticks: u32,
        pub panel: model!(owned PanelCtrl),
    }

    #[model]
    impl DeviceHub {
        pub fn toggle_muted(&mut self) {
            self.muted = !self.muted;
        }
        pub fn bump_ticks(&mut self) {
            self.ticks = self.ticks.saturating_add(1);
        }
    }

    #[mirui::native(event(no_emit), namespace = "device_hub")]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct HardwarePing {
        pub seq: u32,
    }

    impl mirui::input::event::contract::Event for HardwarePing {
        type Route = mirui::input::event::contract::EntityNotification;
        type Source = mirui::input::event::contract::EntitySource;
        type Options = ();
    }

    mirui::native_manifest! {
        pub DeviceHubApi;
        namespace = "device_hub";
        version = 1;
        types: [HardwarePing];
        events: [HardwarePing];
        models: [PanelCtrl, DeviceHub];
    }
}

#[test]
fn host_singleton_model_binds_across_compose_event_system_and_timer() {
    use mirui::api::NativeApi;
    use mirui::prelude::{Fixed, MonoClock};
    use mirui::surface::{InputEvent, PointerButton, PointerKind};
    use mirui::ui::ComputedRect;

    let src = r#"
        use mirui::prelude::*;
        use device_hub::{DeviceHub, HardwarePing};

        #[event]
        fn on_tap(dev: model!(DeviceHub)) {
            dev.toggle_muted();
            dev.panel().set_brightness(220);
        }

        #[event]
        fn on_hw_ping(ev: event!(HardwarePing), dev: model!(DeviceHub)) {
            dev.panel().set_brightness((ev.seq & 0xFF) as u8);
        }

        #[system(export)]
        fn sync_ticks(dev: model!(DeviceHub)) {
            dev.bump_ticks();
        }

        #[timer(every = 50, export)]
        fn poll_label(dev: model!(DeviceHub)) {
            dev.panel().set_label(String::from("timer-fired"));
        }

        #[install(export)]
        pub fn setup(app: &mut Setup<'_>, dev: model!(DeviceHub)) {
            app.add_system(sync_ticks::system(dev));
        }

        #[compose]
        fn child_readout(dev: model!(DeviceHub)) -> Entity {
            ui! {
                Text (text: $ format!("sub:{}", dev.panel().label()))
            }
        }

        #[compose(export)]
        pub fn screen(dev: model!(DeviceHub)) -> Entity {
            ui! {
                Column (id: "root") {
                    Text (text: $ format!("b:{} m:{} t:{}", dev.panel().brightness(), dev.muted(), dev.ticks()))
                    Button (id: "tap_btn", "Tap") on Tap(on_tap::callback(dev))
                    child_readout(dev)
                } on HardwarePing(on_hw_ping::callback(dev))
            }
        }
    "#;

    let compiler = Compiler::new().with_api(host_singleton_ext::DeviceHubApi::description());
    let module = compile_with(&compiler, src).unwrap_or_else(|e| panic!("{e}"));

    let mut app: Headless = App::headless(160, 80);
    app.add_resource(MonoClock::manual(0));
    let vm_rt = VmRuntime::new()
        .with_native_api::<host_singleton_ext::DeviceHubApi>()
        .unwrap();
    app.add_resource(vm_rt);

    let host_dev = app
        .add_model(host_singleton_ext::DeviceHub {
            muted: false,
            ticks: 0,
            panel: host_singleton_ext::PanelCtrl {
                brightness: 100,
                label: String::from("boot"),
            }
            .into(),
        })
        .finish();

    let id = app.load_module(&module).unwrap().id();
    app.install_module((id, "setup")).unwrap();
    VmRuntime::install_scheduler_exports(&mut app, id).unwrap();

    let root = app.spawn_root().id();
    VmRuntime::mount(&mut app.world, root, id, "screen", &[]).unwrap();
    app.step();

    // Host system bumped ticks once on step(); reactive binding reflects live host model!
    let tree1 = dump_tree(&app.world, root);
    assert!(tree1.contains("b:100 m:false t:1"), "{tree1}");
    assert!(tree1.contains("sub:boot"), "{tree1}");

    // Host-side mutation immediately updates dynamic VM reactive UI.
    host_dev.panel().set_brightness(155);
    app.step();
    let tree2 = dump_tree(&app.world, root);
    assert!(tree2.contains("b:155 m:false t:2"), "{tree2}");

    // Clicking the button invokes `#[event] fn on_tap(dev: model!(DeviceHub))` and updates host Rust model.
    let btn = app.world.find_by_id("tap_btn").unwrap();
    let rect = app.world.get::<ComputedRect>(btn).unwrap().0;
    let cx = rect.x + rect.w / Fixed::from_int(2);
    let cy = rect.y + rect.h / Fixed::from_int(2);
    app.send_input(InputEvent::PointerDown {
        button: PointerButton::Primary,
        kind: PointerKind::Mouse,
        id: 0,
        x: cx,
        y: cy,
    });
    app.step();
    app.send_input(InputEvent::PointerUp {
        button: PointerButton::Primary,
        kind: PointerKind::Mouse,
        id: 0,
        x: cx,
        y: cy,
    });
    app.step();
    assert!(host_dev.muted());
    assert_eq!(host_dev.panel().brightness(), 220);
    let tree3 = dump_tree(&app.world, root);
    assert!(tree3.contains("b:220 m:true"), "{tree3}");

    // Advancing MonoClock triggers `#[timer(every = 50, export)] fn poll_label(dev: model!(DeviceHub))`.
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .set_ns(60_000_000);
    app.step();
    assert_eq!(host_dev.panel().label(), "timer-fired");
    let tree4 = dump_tree(&app.world, root);
    assert!(tree4.contains("sub:timer-fired"), "{tree4}");

    // Host broadcasting custom extension entity event reaches bare `on HardwarePing(...)` handler.
    assert_eq!(
        app.broadcast_entity_event(host_singleton_ext::HardwarePing { seq: 173 }),
        1
    );
    app.step();
    assert_eq!(host_dev.panel().brightness(), 173);
}
