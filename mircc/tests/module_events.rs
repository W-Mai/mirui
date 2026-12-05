//! Events a module declares (`#[event] struct`) and events a native API
//! describes, handled and emitted from a dynamic module the way native code
//! does: emission order and handler order match the native build, payloads
//! arrive whole, and a reload leaves no listener of the old revision.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use support::Headless;
use support::conformance::{Dual, compile_with, tap, text};

mod declared {
    use super::{Compiler, Dual};

    crate::dual_module!(module {
        #[event]
        pub struct Ping {
            pub count: i32,
            pub big: bool,
            pub step: Fixed,
            pub a: u32,
            pub b: u32,
            pub c: u32,
        }

        #[model(export)]
        pub struct P {
            #[observe]
            pub v: i32,
        }

        #[model]
        impl P {
            pub fn new() -> Self {
                Self { v: 0 }
            }

            pub fn add(&mut self, n: i32) {
                self.v = self.v * 10 + n;
            }
        }

        #[event]
        fn fire(me: entity!(), c: commands!()) {
            c.emit(me, Ping { count: 3, big: true, step: Fixed::ONE, a: 1, b: 2, c: 7 });
            c.emit(me, Ping { count: 4, big: false, step: Fixed::ZERO, a: 1, b: 2, c: 8 });
        }

        #[event]
        fn got(p: model!(P), e: event!(Ping)) {
            if e.big {
                p.add(e.count);
            } else {
                p.add(e.count + 1);
            }
        }

        #[event]
        fn also(p: model!(P), e: event!(Ping)) {
            if e.c == 7 {
                p.add(7);
            } else {
                p.add(8);
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(P)) -> Entity {
            ui! {
                Column {
                    Text (id: "out", capacity: 32, "{}", m.v())
                    Button (id: "go", "go")
                        on Tap(fire::callback())
                        on Ping::EVENT(got::callback(m.clone()))
                        on Ping::EVENT(also::callback(m.clone()))
                }
            }
        }
    });

    #[test]
    fn module_events_reach_handlers_in_native_order() {
        let compiler = Compiler::new().with_new_pipeline();
        let mut dual = Dual::with_compiler(
            &compiler,
            module::SOURCE,
            "panel",
            (160, 80),
            |app, root| {
                let model = app.add_model(module::P::new()).finish();
                app.compose(root, module::panel(model));
            },
        );
        dual.tap("go");
        // Both handlers run for each event, in emission order.
        assert_eq!(dual.same_text("out"), "3758");
        dual.tap("go");
        assert_eq!(dual.same_text("out"), "37583758");
    }

    /// The typed pipeline holds the handlers: `fire` stages its events and
    /// `got` reads the payload slots itself.
    #[test]
    fn typed_handlers_emit_and_read_module_events() {
        use mirvm::format::{Inst, Op};
        let compiler = Compiler::new().with_new_pipeline();
        let module =
            super::compile_with(&compiler, module::SOURCE).unwrap_or_else(|e| panic!("{e}"));
        let view = module.view().unwrap();
        let ops = |name: &str| -> Vec<Op> {
            let index = view
                .find_function(name)
                .unwrap_or_else(|| panic!("no `{name}`"));
            view.function_code(view.get_function(index).unwrap())
                .unwrap()
                .chunks_exact(4)
                .filter_map(|bytes| Inst::from_bytes(bytes.try_into().unwrap()))
                .map(|inst| inst.op)
                .collect()
        };
        assert_eq!(
            ops("fire").iter().filter(|op| **op == Op::CmdEmit).count(),
            2
        );
        assert_eq!(
            ops("got")
                .iter()
                .filter(|op| **op == Op::LoadEventSlot)
                .count(),
            6
        );
    }
}

mod implemented {
    use super::{Compiler, Dual};

    crate::dual_module!(module {
        use mirui::input::event::contract::{EntityNotification, EntitySource};

        /// Declared the native way, next to an `#[event]` callback.
        pub struct Pong {
            pub n: i32,
        }

        impl Event for Pong {
            type Route = EntityNotification;
            type Source = EntitySource;
            type Options = ();
        }

        #[model(export)]
        pub struct P {
            #[observe]
            pub v: i32,
        }

        #[model]
        impl P {
            pub fn new() -> Self {
                Self { v: 0 }
            }

            pub fn add(&mut self, n: i32) {
                self.v = self.v * 10 + n;
            }
        }

        #[event]
        fn fire(me: entity!(), c: commands!()) {
            c.emit(me, Pong { n: 4 });
        }

        #[event]
        fn got(p: model!(P), e: event!(Pong)) {
            p.add(e.n);
        }

        #[compose(export)]
        pub fn panel(m: model!(P)) -> Entity {
            ui! {
                Column {
                    Text (id: "out", capacity: 16, "{}", m.v())
                    Button (id: "go", "go")
                        on Tap(fire::callback())
                        on Pong::EVENT(got::callback(m.clone()))
                }
            }
        }
    });

    #[test]
    fn a_native_event_impl_declares_a_module_event() {
        let compiler = Compiler::new().with_new_pipeline();
        let mut dual = Dual::with_compiler(
            &compiler,
            module::SOURCE,
            "panel",
            (160, 80),
            |app, root| {
                let model = app.add_model(module::P::new()).finish();
                app.compose(root, module::panel(model));
            },
        );
        dual.tap("go");
        dual.tap("go");
        assert_eq!(dual.same_text("out"), "44");
    }

    /// The typed pipeline holds both handlers of the native-form event.
    #[test]
    fn typed_handlers_take_the_native_form_event() {
        let compiler = Compiler::new().with_new_pipeline();
        let module =
            super::compile_with(&compiler, module::SOURCE).unwrap_or_else(|e| panic!("{e}"));
        let view = module.view().unwrap();
        assert!(view.find_function("fire").is_some());
        assert!(view.find_function("got").is_some());
    }
}

/// Only the notification form native code can install is a module event.
#[test]
fn other_event_impls_are_rejected() {
    let error = Compiler::new()
        .with_new_pipeline()
        .compile_str(
            "pub struct Poke { pub n: i32 }\n\
             impl Event for Poke { type Route = EntityBubble; type Source = EntitySource; type Options = (); }\n",
        )
        .expect_err("rejected")
        .to_string();
    assert!(error.contains("EntityNotification"), "{error}");
}

/// A reload hands out new event keys and remounts: only the new revision's
/// handler runs, once.
#[test]
fn a_reload_leaves_no_listener_of_the_old_revision() {
    let source = |n: i32| {
        format!(
            r#"
            #[event]
            pub struct Ping {{ pub n: i32 }}

            #[model(export)]
            pub struct P {{
                #[observe]
                pub v: i32,
            }}

            #[model]
            impl P {{
                pub fn new() -> Self {{ Self {{ v: 0 }} }}
                pub fn add(&mut self, n: i32) {{ self.v += n; }}
            }}

            #[event]
            fn fire(me: entity!(), c: commands!()) {{
                c.emit(me, Ping {{ n: {n} }});
            }}

            #[event]
            fn got(p: model!(P), e: event!(Ping)) {{
                p.add(e.n);
            }}

            #[compose(export)]
            pub fn panel(m: model!(P)) -> Entity {{
                ui! {{
                    Column {{
                        Text (id: "out", capacity: 16, "{{}}", m.v())
                        Button (id: "go", "go")
                            on Tap(fire::callback())
                            on Ping::EVENT(got::callback(m.clone()))
                    }}
                }}
            }}
            "#
        )
    };
    let compiler = Compiler::new().with_new_pipeline();
    let compile = |n| compile_with(&compiler, &source(n)).unwrap_or_else(|e| panic!("{e}"));
    let mut app: Headless = App::headless(160, 80);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let id = app.load_module(&compile(1)).expect("load").id();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).expect("mount");
    app.step();
    tap(&mut app, "go", 10_000);
    app.step();
    assert_eq!(text(&app.world, "out").unwrap(), "1");

    VmRuntime::reload_module(&mut app.world, id, &compile(100)).expect("reload");
    app.step();
    tap(&mut app, "go", 20_000);
    app.step();
    assert_eq!(text(&app.world, "out").unwrap(), "101");
}

mod ext_ev {
    use mirui::input::event::contract::{EntityBubble, EntityNotification, EntitySource, Event};
    use mirui::types::Fixed;

    /// An event a native extension describes and modules may emit.
    #[mirui::native(namespace = "ext_ev", event)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Beep {
        pub n: i32,
        pub loud: bool,
        pub gain: Fixed,
    }

    impl Event for Beep {
        type Route = EntityNotification;
        type Source = EntitySource;
        type Options = ();
    }

    /// A bubbling event that is not a gesture: native `on Poke` does not
    /// compile.
    #[mirui::native(namespace = "ext_ev", event(no_emit))]
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Poke {
        pub n: i32,
    }

    impl Event for Poke {
        type Route = EntityBubble;
        type Source = EntitySource;
        type Options = ();
    }

    mirui::native_manifest! {
        pub ExtEv;
        namespace = "ext_ev";
        version = 1;
        types: [Beep, Poke];
        events: [Beep, Poke];
    }
}

/// The native build of [`DESCRIBED`].
#[mirui::module]
mod described_native {
    use super::ext_ev::Beep;
    use mirui::prelude::*;
    use mirui::ui::widgets::*;

    #[model(export)]
    pub struct P {
        #[observe]
        pub v: i32,
    }

    #[model]
    impl P {
        pub fn new() -> Self {
            Self { v: 0 }
        }

        pub fn add(&mut self, n: i32) {
            self.v = self.v * 10 + n;
        }
    }

    #[event]
    fn fire(me: entity!(), c: commands!()) {
        c.emit(
            me,
            Beep {
                n: 2,
                loud: true,
                gain: Fixed::ONE,
            },
        );
        c.emit(
            me,
            Beep {
                n: 5,
                loud: false,
                gain: Fixed::ZERO,
            },
        );
    }

    #[event]
    fn got(p: model!(P), e: event!(Beep)) {
        if e.loud {
            p.add(e.n);
        } else {
            p.add(e.n + 1);
        }
    }

    #[event]
    fn also(p: model!(P), e: event!(Beep)) {
        if e.gain == Fixed::ONE {
            p.add(8);
        } else {
            p.add(7);
        }
    }

    #[compose(export)]
    pub fn panel(m: model!(P)) -> Entity {
        ui! {
            Column {
                Text (id: "out", capacity: 32, "{}", m.v())
                Button (id: "go", "go")
                    on Tap(fire::callback())
                    on Beep::EVENT(got::callback(m.clone()))
                    on Beep::EVENT(also::callback(m.clone()))
            }
        }
    }
}

/// The same module for the VM: `Beep` comes from the `ext_ev` description.
const DESCRIBED: &str = r#"
    #[model(export)]
    pub struct P {
        #[observe]
        pub v: i32,
    }

    #[model]
    impl P {
        pub fn new() -> Self {
            Self { v: 0 }
        }

        pub fn add(&mut self, n: i32) {
            self.v = self.v * 10 + n;
        }
    }

    #[event]
    fn fire(me: entity!(), c: commands!()) {
        c.emit(me, Beep { n: 2, loud: true, gain: Fixed::ONE });
        c.emit(me, Beep { n: 5, loud: false, gain: Fixed::ZERO });
    }

    #[event]
    fn got(p: model!(P), e: event!(Beep)) {
        if e.loud {
            p.add(e.n);
        } else {
            p.add(e.n + 1);
        }
    }

    #[event]
    fn also(p: model!(P), e: event!(Beep)) {
        if e.gain == Fixed::ONE {
            p.add(8);
        } else {
            p.add(7);
        }
    }

    #[compose(export)]
    pub fn panel(m: model!(P)) -> Entity {
        ui! {
            Column {
                Text (id: "out", capacity: 32, "{}", m.v())
                Button (id: "go", "go")
                    on Tap(fire::callback())
                    on Beep::EVENT(got::callback(m.clone()))
                    on Beep::EVENT(also::callback(m.clone()))
            }
        }
    }
"#;

#[test]
fn described_events_emit_and_handle_in_native_order() {
    use mirui::api::NativeApi;
    let compiler = Compiler::new()
        .with_new_pipeline()
        .with_api(ext_ev::ExtEv::description());
    let module = compile_with(&compiler, DESCRIBED).unwrap_or_else(|e| panic!("{e}"));

    let mut native: Headless = App::headless(160, 80);
    native.with_default_widgets();
    let root = native.spawn_root().id();
    let model = native.add_model(described_native::P::new()).finish();
    native.compose(root, described_native::panel(model));
    native.step();

    let mut vm: Headless = App::headless(160, 80);
    vm.with_default_widgets();
    match vm.world.resource_mut::<VmRuntime>() {
        Some(rt) => rt.registry.register_native::<ext_ev::ExtEv>().unwrap(),
        None => vm
            .world
            .insert_resource(VmRuntime::new().with_native_api::<ext_ev::ExtEv>().unwrap()),
    }
    let root = vm.spawn_root().id();
    let id = vm.load_module(&module).expect("load").id();
    VmRuntime::mount(&mut vm.world, root, id, "panel", &[]).expect("mount");
    vm.step();

    for (round, now) in [(1, 10_000), (2, 20_000)] {
        for app in [&mut native, &mut vm] {
            tap(app, "go", now);
            app.step();
        }
        let native_text = text(&native.world, "out").unwrap();
        assert_eq!(
            native_text,
            text(&vm.world, "out").unwrap(),
            "round {round}"
        );
        assert_eq!(native_text, if round == 1 { "2867" } else { "28672867" });
    }
}

/// Native `on E` installs a bubbling event only for a gesture, so a
/// described bubbling event that is not one is rejected at compile time.
#[test]
fn a_bubbling_event_that_is_not_a_gesture_is_rejected() {
    use mirui::api::NativeApi;
    let source = r#"
        #[event]
        fn poked() {}

        #[compose(export)]
        pub fn panel() -> Entity {
            ui! {
                Column on Poke(poked::callback())
            }
        }
    "#;
    let compiler = Compiler::new()
        .with_new_pipeline()
        .with_api(ext_ev::ExtEv::description());
    let error = compile_with(&compiler, source)
        .expect_err("rejected")
        .to_string();
    assert!(
        error.contains("M0228") && error.contains("not a gesture"),
        "{error}"
    );
    // The same compose with a gesture compiles.
    compile_with(&compiler, &source.replace("Poke(", "Tap(")).unwrap_or_else(|e| panic!("{e}"));
}
